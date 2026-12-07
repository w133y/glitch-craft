// Режими накладання W3C і змішування шару (паритет з gc_algos::blend::mix_layer).
struct P { w: u32, h: u32, mode: u32, opacity: f32, has_mask: u32 }
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> acc: array<u32>;
@group(0) @binding(2) var<storage, read> top: array<u32>;
@group(0) @binding(3) var<storage, read> mask: array<u32>;
@group(0) @binding(4) var<storage, read_write> dst: array<u32>;

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    var k = clamp(p.opacity, 0.0, 1.0);
    if (p.has_mask != 0u) {
        k *= f32((mask[i >> 2u] >> ((i & 3u) * 8u)) & 255u) / 255.0;
    }
    let braw = acc[i];
    if (k <= 0.0) {
        dst[i] = braw;
        return;
    }
    let b = unpack(braw);
    let s = unpack(top[i]);
    let bl = blend(p.mode, b.rgb, s.rgb);
    let c = b.rgb + (bl - b.rgb) * k;
    let ab = f32(braw >> 24u);
    let as_ = f32(top[i] >> 24u);
    let a = u32(floor(ab + (as_ - ab) * k + 0.5));
    dst[i] = q(c.r) | (q(c.g) << 8u) | (q(c.b) << 16u) | (min(a, 255u) << 24u);
}
