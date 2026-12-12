//! GPU acceleration on wgpu: context, buffers, a compute pipeline cache, dispatch and readback.
//!
//! Images live in `array<u32>` storage buffers (RGBA8, `unpack4x8unorm`/`pack4x8unorm`),
//! intermediate data — `array<vec4<f32>>`. Each kernel is a separate WGSL module (`common.wgsl` +
//! the kernel code) with bind group 0: `@binding(0)` — uniform parameters, then the buffers in order.
//! Any error (limits, validation, device loss) → `None`, and the caller takes the CPU path.
pub mod accel;

pub use accel::GpuAccel;

use gc_core::Image;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

pub(crate) const COMMON: &str = include_str!("shaders/common.wgsl");

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    name: String,
    pipelines: Mutex<HashMap<&'static str, Option<Arc<wgpu::ComputePipeline>>>>,
}

/// Kernel parameters: a sequence of 32-bit words (u32 / f32 / i32), aligned to 16 bytes.
#[derive(Default, Clone)]
pub struct Uniforms(Vec<u32>);

impl Uniforms {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn u(mut self, v: u32) -> Self {
        self.0.push(v);
        self
    }
    pub fn i(mut self, v: i32) -> Self {
        self.0.push(v as u32);
        self
    }
    pub fn f(mut self, v: f32) -> Self {
        self.0.push(v.to_bits());
        self
    }
    fn bytes(&self) -> Vec<u8> {
        // The buffer is at least 128 bytes: if the caller passed fewer fields than the WGSL struct has,
        // the rest reads as zeros instead of a validation error (the largest struct is 112 bytes).
        let mut w = self.0.clone();
        while w.len() < 32 || !w.len().is_multiple_of(4) {
            w.push(0);
        }
        bytemuck::cast_slice(&w).to_vec()
    }
}

/// The number of 16×16 workgroups for a w×h image.
pub fn groups(w: u32, h: u32) -> (u32, u32) {
    (w.div_ceil(16), h.div_ceil(16))
}

impl Gpu {
    /// A headless context on the most powerful adapter with its maximum limits.
    pub fn new() -> Option<Self> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("glitch-craft"),
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .ok()?;
        let info = adapter.get_info();
        Some(Self::from_device(
            device,
            queue,
            &format!("{} ({:?})", info.name, info.backend),
        ))
    }

    /// Use an already created device (e.g. eframe).
    pub fn from_device(device: wgpu::Device, queue: wgpu::Queue, name: &str) -> Self {
        Self {
            device,
            queue,
            name: name.into(),
            pipelines: Mutex::new(HashMap::new()),
        }
    }

    pub fn adapter_name(&self) -> &str {
        &self.name
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    fn fits(&self, bytes: u64) -> bool {
        let l = self.device.limits();
        bytes <= l.max_storage_buffer_binding_size && bytes <= l.max_buffer_size
    }

    fn padded(bytes: u64) -> u64 {
        bytes.max(16).next_multiple_of(4)
    }

    /// A storage buffer with data (u32/f32/…).
    pub fn data<T: bytemuck::Pod>(&self, data: &[T]) -> Option<wgpu::Buffer> {
        let raw = bytemuck::cast_slice::<T, u8>(data);
        let size = Self::padded(raw.len() as u64);
        if !self.fits(size) {
            return None;
        }
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Without an intermediate copy: the tail (if the data is not a multiple of 4 or < 16 bytes) is written separately.
        let body = raw.len() / 4 * 4;
        if body > 0 {
            self.queue.write_buffer(&buf, 0, &raw[..body]);
        }
        if body < size as usize {
            let mut tail = raw[body..].to_vec();
            tail.resize(size as usize - body, 0);
            self.queue.write_buffer(&buf, body as u64, &tail);
        }
        Some(buf)
    }

    pub fn image(&self, img: &Image) -> Option<wgpu::Buffer> {
        self.data::<u8>(img.as_raw())
    }

    /// An empty storage buffer of `bytes` bytes.
    pub fn scratch(&self, bytes: u64) -> Option<wgpu::Buffer> {
        let size = Self::padded(bytes);
        if !self.fits(size) {
            return None;
        }
        Some(self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }))
    }

    /// The compiled pipeline of kernel `name` (cached, failure included).
    /// `src` — the code without `common.wgsl`. A compile error → `None`, so the effect runs on
    /// the CPU. That includes the shader compiler failing inside the driver stack (an Internal
    /// error, e.g. FXC on Direct3D 12), which wgpu would otherwise treat as fatal.
    pub fn pipeline(&self, name: &'static str, src: &str) -> Option<Arc<wgpu::ComputePipeline>> {
        let mut cache = self.pipelines.lock().expect("pipeline cache");
        cache
            .entry(name)
            .or_insert_with(|| {
                let internal = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
                let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
                let module = self
                    .device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some(name),
                        source: wgpu::ShaderSource::Wgsl(
                            format!(
                                "{COMMON}
{src}"
                            )
                            .into(),
                        ),
                    });
                let pl = self
                    .device
                    .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(name),
                        layout: None,
                        module: &module,
                        entry_point: Some("main"),
                        compilation_options: Default::default(),
                        cache: None,
                    });
                let invalid = pollster::block_on(scope.pop());
                match invalid.or(pollster::block_on(internal.pop())) {
                    None => Some(Arc::new(pl)),
                    Some(e) => {
                        eprintln!("gc-gpu: kernel '{name}' failed: {e}");
                        None
                    }
                }
            })
            .clone()
    }

    /// Start a sequence of dispatches; validation/memory errors are caught until `finish`.
    pub fn job(&self) -> Job<'_> {
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        Job {
            gpu: self,
            enc: self.device.create_command_encoder(&Default::default()),
            scopes: Some((scope, oom)),
        }
    }
}

pub struct Job<'a> {
    gpu: &'a Gpu,
    enc: wgpu::CommandEncoder,
    scopes: Option<(wgpu::ErrorScopeGuard, wgpu::ErrorScopeGuard)>,
}

impl Job<'_> {
    /// One dispatch: bind group 0 = [uniform, buffers…], a grid of `groups` workgroups.
    pub fn dispatch(
        &mut self,
        pipeline: &wgpu::ComputePipeline,
        uniforms: &Uniforms,
        buffers: &[&wgpu::Buffer],
        groups: (u32, u32),
    ) {
        let dev = &self.gpu.device;
        let ubuf = dev.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &uniforms.bytes(),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: ubuf.as_entire_binding(),
        }];
        for (i, b) in buffers.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: i as u32 + 1,
                resource: b.as_entire_binding(),
            });
        }
        let bg = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = self.enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(groups.0.max(1), groups.1.max(1), 1);
    }

    /// Copy a buffer to a buffer (the sizes must match `bytes`).
    pub fn copy(&mut self, from: &wgpu::Buffer, to: &wgpu::Buffer, bytes: u64) {
        self.enc.copy_buffer_to_buffer(from, 0, to, 0, bytes);
    }

    fn check(&mut self) -> bool {
        let Some((v, o)) = self.scopes.take() else {
            return true;
        };
        let oom = pollster::block_on(o.pop());
        let val = pollster::block_on(v.pop());
        for e in oom.iter().chain(val.iter()) {
            eprintln!("gc-gpu: job failed: {e}");
        }
        oom.is_none() && val.is_none()
    }

    /// Run without reading the result.
    pub fn submit(mut self) -> Option<()> {
        let enc = std::mem::replace(
            &mut self.enc,
            self.gpu.device.create_command_encoder(&Default::default()),
        );
        self.gpu.queue.submit([enc.finish()]);
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .ok()?;
        self.check().then_some(())
    }

    /// Run and read a w×h RGBA8 image from buffer `out`.
    pub fn read_image(mut self, out: &wgpu::Buffer, w: u32, h: u32) -> Option<Image> {
        let bytes = w as u64 * h as u64 * 4;
        let staging = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: Gpu::padded(bytes),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.enc
            .copy_buffer_to_buffer(out, 0, &staging, 0, Gpu::padded(bytes));
        let enc = std::mem::replace(
            &mut self.enc,
            self.gpu.device.create_command_encoder(&Default::default()),
        );
        self.gpu.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        staging.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .ok()?;
        let ok = self.check();
        rx.recv().ok()?.ok()?;
        if !ok {
            return None;
        }
        let view = staging.get_mapped_range(..).ok()?;
        let data = view[..bytes as usize].to_vec();
        drop(view);
        staging.unmap();
        Image::from_raw(w, h, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const COPY: &str = r#"
struct P { w: u32, h: u32 }
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> src: array<u32>;
@group(0) @binding(2) var<storage, read_write> dst: array<u32>;
@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    dst[i] = pack(unpack(src[i]));
}
"#;

    pub(crate) fn gpu() -> Option<Gpu> {
        let g = Gpu::new();
        if g.is_none() {
            eprintln!("no GPU adapter — skipping");
        }
        g
    }

    #[test]
    fn copy_kernel_round_trips() {
        let Some(g) = gpu() else { return };
        let img = Image::from_fn(37, 21, |x, y| {
            Rgba([x as u8 * 7, y as u8 * 11, 200, (x + y) as u8])
        });
        let src = g.image(&img).unwrap();
        let dst = g.scratch(37 * 21 * 4).unwrap();
        let pl = g.pipeline("test-copy", COPY).unwrap();
        let mut job = g.job();
        job.dispatch(
            &pl,
            &Uniforms::new().u(37).u(21),
            &[&src, &dst],
            groups(37, 21),
        );
        assert_eq!(job.read_image(&dst, 37, 21).unwrap(), img);
    }

    #[test]
    fn broken_kernel_is_none_not_panic() {
        let Some(g) = gpu() else { return };
        assert!(g.pipeline("test-broken", "fn main( {").is_none());
        assert!(
            g.pipeline("test-broken", "fn main( {").is_none(),
            "cached failure"
        );
    }

    #[test]
    fn over_limit_is_none() {
        let Some(g) = gpu() else { return };
        assert!(g.scratch(u64::MAX / 2).is_none());
    }
}
