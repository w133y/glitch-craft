// Режими накладання W3C і змішування шару (паритет з gc_algos::blend::mix_layer).
struct P { w: u32, h: u32, mode: u32, opacity: f32, has_mask: u32 }
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> acc: array<u32>;
@group(0) @binding(2) var<storage, read> top: array<u32>;
@group(0) @binding(3) var<storage, read> mask: array<u32>;
@group(0) @binding(4) var<storage, read_write> dst: array<u32>;

fn lum3(c: vec3<f32>) -> f32 {
    return 0.3 * c.r + 0.59 * c.g + 0.11 * c.b;
}

fn clip_color(c: vec3<f32>) -> vec3<f32> {
    let l = lum3(c);
    let n = min(min(c.r, c.g), c.b);
    let x = max(max(c.r, c.g), c.b);
    var o = c;
    if (n < 0.0) {
        o = l + (o - l) * l / (l - n);
    }
    if (x > 1.0) {
        o = l + (o - l) * (1.0 - l) / (x - l);
    }
    return o;
}

fn set_lum(c: vec3<f32>, l: f32) -> vec3<f32> {
    return clip_color(c + (l - lum3(c)));
}

fn sat3(c: vec3<f32>) -> f32 {
    return max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b);
}

fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    var v = c;
    var i0 = 0u;
    var i1 = 1u;
    var i2 = 2u;
    // Стабільне сортування індексів за значенням (як sort_by на CPU).
    if (v[i0] > v[i1]) { let t = i0; i0 = i1; i1 = t; }
    if (v[i1] > v[i2]) { let t = i1; i1 = i2; i2 = t; }
    if (v[i0] > v[i1]) { let t = i0; i0 = i1; i1 = t; }
    var o = vec3<f32>(0.0);
    if (v[i2] > v[i0]) {
        o[i1] = (v[i1] - v[i0]) * s / (v[i2] - v[i0]);
        o[i2] = s;
    }
    return o;
}

fn hard_light(cb: f32, cs: f32) -> f32 {
    if (cs <= 0.5) {
        return cb * 2.0 * cs;
    }
    let s = 2.0 * cs - 1.0;
    return cb + s - cb * s;
}

fn soft_light(cb: f32, cs: f32) -> f32 {
    if (cs <= 0.5) {
        return cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb);
    }
    var d: f32;
    if (cb <= 0.25) {
        d = ((16.0 * cb - 12.0) * cb + 4.0) * cb;
    } else {
        d = sqrt(cb);
    }
    return cb + (2.0 * cs - 1.0) * (d - cb);
}

fn sep(mode: u32, cb: f32, cs: f32) -> f32 {
    switch mode {
        case 1u: { return cb * cs; }
        case 2u: { return cb + cs - cb * cs; }
        case 3u: { return hard_light(cs, cb); }
        case 4u: { return min(cb, cs); }
        case 5u: { return max(cb, cs); }
        case 6u: {
            if (cb == 0.0) { return 0.0; }
            if (cs >= 1.0) { return 1.0; }
            return min(cb / (1.0 - cs), 1.0);
        }
        case 7u: {
            if (cb >= 1.0) { return 1.0; }
            if (cs <= 0.0) { return 0.0; }
            return 1.0 - min((1.0 - cb) / cs, 1.0);
        }
        case 8u: { return hard_light(cb, cs); }
        case 9u: { return soft_light(cb, cs); }
        case 10u: { return abs(cb - cs); }
        case 11u: { return cb + cs - 2.0 * cb * cs; }
        default: { return cs; }
    }
}

fn blend(mode: u32, cb: vec3<f32>, cs: vec3<f32>) -> vec3<f32> {
    switch mode {
        case 0u: { return cs; }
        case 12u: { return set_lum(set_sat(cs, sat3(cb)), lum3(cb)); }
        case 13u: { return set_lum(set_sat(cb, sat3(cs)), lum3(cb)); }
        case 14u: { return set_lum(cs, lum3(cb)); }
        case 15u: { return set_lum(cb, lum3(cs)); }
        default: {
            return vec3<f32>(sep(mode, cb.r, cs.r), sep(mode, cb.g, cs.g), sep(mode, cb.b, cs.b));
        }
    }
}

fn q(v: f32) -> u32 {
    return u32(floor(clamp(v, 0.0, 1.0) * 255.0 + 0.5));
}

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
