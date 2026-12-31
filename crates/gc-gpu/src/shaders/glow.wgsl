// Epsilon Glow (parity with gc_algos::postfx::epsilon_glow, parameters from glow_plan).
// op 0: bright pixels → a reduced grid; op 1: convolution with taps; op 2: upsample + screen.
struct P { w: u32, h: u32, sw: u32, sh: u32, f: u32, op: u32, ntaps: u32, t0: f32, t1: f32, norm: f32, gain: f32 }
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> src: array<u32>;
@group(0) @binding(2) var<storage, read> taps: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> small: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> glow: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> dst: array<u32>;

fn smoothstep_or_step(e0: f32, e1: f32, x: f32) -> f32 {
    if (e1 <= e0) {
        return select(0.0, 1.0, x >= e0);
    }
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn q(v: f32) -> u32 {
    return u32(floor(clamp(v, 0.0, 1.0) * 255.0 + 0.5));
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (p.op == 0u) {
        if (id.x >= p.sw || id.y >= p.sh) { return; }
        var acc = vec3<f32>(0.0);
        var n = 0.0;
        for (var y = id.y * p.f; y < min((id.y + 1u) * p.f, p.h); y++) {
            for (var x = id.x * p.f; x < min((id.x + 1u) * p.f, p.w); x++) {
                let c = unpack(src[y * p.w + x]).rgb;
                acc += c * smoothstep_or_step(p.t0, p.t1, luma(c));
                n += 1.0;
            }
        }
        small[id.y * p.sw + id.x] = vec4<f32>(acc / n, 0.0);
    } else if (p.op == 1u) {
        if (id.x >= p.sw || id.y >= p.sh) { return; }
        var acc = vec3<f32>(0.0);
        for (var k = 0u; k < p.ntaps; k++) {
            let t = taps[k];
            let sx = i32(id.x) + i32(t.x);
            let sy = i32(id.y) + i32(t.y);
            if (sx >= 0 && sx < i32(p.sw) && sy >= 0 && sy < i32(p.sh)) {
                acc += small[u32(sy) * p.sw + u32(sx)].rgb * t.z;
            }
        }
        glow[id.y * p.sw + id.x] = vec4<f32>(acc / p.norm, 0.0);
    } else {
        if (id.x >= p.w || id.y >= p.h) { return; }
        let fs = f32(p.f);
        let gx = clamp((f32(id.x) + 0.5) / fs - 0.5, 0.0, f32(p.sw - 1u));
        let gy = clamp((f32(id.y) + 0.5) / fs - 0.5, 0.0, f32(p.sh - 1u));
        let x0 = u32(floor(gx));
        let y0 = u32(floor(gy));
        let x1 = min(x0 + 1u, p.sw - 1u);
        let y1 = min(y0 + 1u, p.sh - 1u);
        let tx = gx - f32(x0);
        let ty = gy - f32(y0);
        let a = glow[y0 * p.sw + x0].rgb;
        let b = glow[y0 * p.sw + x1].rgb;
        let c = glow[y1 * p.sw + x0].rgb;
        let d = glow[y1 * p.sw + x1].rgb;
        let gv = clamp(((a * (1.0 - tx) + b * tx) * (1.0 - ty) + (c * (1.0 - tx) + d * tx) * ty) * p.gain,
            vec3<f32>(-1.0), vec3<f32>(1.0));
        let i = id.y * p.w + id.x;
        let raw = src[i];
        let base = unpack(raw).rgb;
        // A negative glow darkens.
        let o = select(base + gv - base * gv, base * (1.0 + gv), gv < vec3<f32>(0.0));
        dst[i] = q(o.r) | (q(o.g) << 8u) | (q(o.b) << 16u) | (raw & 0xff000000u);
    }
}
