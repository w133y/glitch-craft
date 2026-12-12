// Adjustments (parity with gc_algos::adjust). One module — several kernels, chosen via p.op:
// 0 unpack (src → a), 1 denoise (a → b), 2 box over rows, 3 box over columns (a → b),
// 4 sharpen (a, b → a), 5 point + pack (a, src.alpha → out), 6 point straight from src → out.
struct P {
    w: u32, h: u32, op: u32, r: u32,
    amount: f32, bright: f32, contrast: f32, gamma: f32,
    sa: f32, ha: f32, mexp: f32, sat: f32,
    has_hue: u32, m00: f32, m01: f32, m02: f32,
    m10: f32, m11: f32, m12: f32, m20: f32,
    m21: f32, m22: f32, gray: u32, thr: u32,
    t: f32, tw: f32, invert: u32, has_sat: u32,
    has_curves: u32,
}
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> src: array<u32>;
@group(0) @binding(2) var<storage, read_write> a: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> b: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> out: array<u32>;
// Curves: three tables of 256 (R, G, B), linear between entries (like gc_core::curves::lut).
@group(0) @binding(5) var<storage, read> curves: array<f32>;

fn curve(ch: u32, v: f32) -> f32 {
    let x = clamp(v, 0.0, 1.0) * 255.0;
    let i = min(u32(x), 254u);
    let f = x - f32(i);
    let k = ch * 256u + i;
    return curves[k] + (curves[k + 1u] - curves[k]) * f;
}

fn at(x: i32, y: i32) -> vec3<f32> {
    let cx = clamp(x, 0, i32(p.w) - 1);
    let cy = clamp(y, 0, i32(p.h) - 1);
    return a[u32(cy) * p.w + u32(cx)].rgb;
}

fn smoothstep3(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn powz(v: f32, e: f32) -> f32 {
    if (v <= 0.0) { return 0.0; }
    return pow(v, e);
}

fn tone(v0: f32) -> f32 {
    var v = clamp(v0 * p.bright, 0.0, 1.0);
    v = clamp((v - 0.5) * p.contrast + 0.5, 0.0, 1.0);
    v = powz(v, p.gamma);
    v += p.sa * v * (1.0 - v) * (1.0 - v);
    v += p.ha * v * v * (1.0 - v);
    return powz(clamp(v, 0.0, 1.0), p.mexp);
}

fn q(v: f32) -> u32 {
    return u32(floor(clamp(v, 0.0, 1.0) * 255.0 + 0.5));
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    let x = i32(id.x);
    let y = i32(id.y);
    switch p.op {
        case 0u: {
            a[i] = unpack(src[i]);
        }
        case 1u: {
            let c = a[i].rgb;
            let sr = 0.02 + 0.3 * p.amount;
            let is2 = 1.0 / (2.0 * 1.5 * 1.5);
            let ir2 = 1.0 / (2.0 * sr * sr);
            var acc = vec3<f32>(0.0);
            var ws = 0.0;
            for (var dy = -2; dy <= 2; dy++) {
                for (var dx = -2; dx <= 2; dx++) {
                    let qv = at(x + dx, y + dy);
                    let d = qv - c;
                    let wt = exp(-f32(dx * dx + dy * dy) * is2 - dot(d, d) * ir2);
                    acc += qv * wt;
                    ws += wt;
                }
            }
            b[i] = vec4<f32>(c + (acc / ws - c) * p.amount, 0.0);
        }
        case 2u, 3u: {
            let r = i32(p.r);
            var acc = vec3<f32>(0.0);
            for (var d = -r; d <= r; d++) {
                if (p.op == 2u) { acc += at(x + d, y); } else { acc += at(x, y + d); }
            }
            b[i] = vec4<f32>(acc / f32(2 * r + 1), 0.0);
        }
        case 4u: {
            let c = a[i].rgb;
            a[i] = vec4<f32>(clamp(c + (c - b[i].rgb) * p.amount, vec3<f32>(0.0), vec3<f32>(1.0)), 0.0);
        }
        default: {
            var c0: vec3<f32>;
            if (p.op == 6u) { c0 = unpack(src[i]).rgb; } else { c0 = a[i].rgb; }
            var c = vec3<f32>(tone(c0.r), tone(c0.g), tone(c0.b));
            if (p.has_curves != 0u) {
                c = vec3<f32>(curve(0u, c.r), curve(1u, c.g), curve(2u, c.b));
            }
            if (p.has_sat != 0u) {
                let l = luma(c);
                c = clamp(l + (c - l) * p.sat, vec3<f32>(0.0), vec3<f32>(1.0));
            }
            if (p.has_hue != 0u) {
                c = clamp(vec3<f32>(
                    p.m00 * c.r + p.m01 * c.g + p.m02 * c.b,
                    p.m10 * c.r + p.m11 * c.g + p.m12 * c.b,
                    p.m20 * c.r + p.m21 * c.g + p.m22 * c.b), vec3<f32>(0.0), vec3<f32>(1.0));
            }
            if (p.gray != 0u) {
                c = vec3<f32>(luma(c));
            }
            if (p.thr != 0u) {
                let l = luma(c);
                var v: f32;
                if (p.tw <= 0.0) {
                    v = select(0.0, 1.0, l >= p.t);
                } else {
                    v = smoothstep3(p.t - p.tw / 2.0, p.t + p.tw / 2.0, l);
                }
                c = vec3<f32>(v);
            }
            if (p.invert != 0u) {
                c = 1.0 - c;
            }
            out[i] = q(c.r) | (q(c.g) << 8u) | (q(c.b) << 16u) | (src[i] & 0xff000000u);
        }
    }
}
