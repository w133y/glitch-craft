// Tint and Chromatic (parity with gc_algos::postfx).
// op 0: tint — c + (blend(c, color) − c)·k; op 1: chromatic — the channel from x − shift.
struct P { w: u32, h: u32, op: u32, mode: u32, k: f32, cr: f32, cg: f32, cb: f32, sr: i32, sg: i32, sb: i32 }
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> src: array<u32>;
@group(0) @binding(2) var<storage, read_write> dst: array<u32>;

fn byte(v: u32, ch: u32) -> u32 {
    return (v >> (ch * 8u)) & 255u;
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    let raw = src[i];
    if (p.op == 0u) {
        let c = unpack(raw).rgb;
        let b = blend(p.mode, c, vec3<f32>(p.cr, p.cg, p.cb));
        let o = c + (b - c) * p.k;
        dst[i] = q(o.r) | (q(o.g) << 8u) | (q(o.b) << 16u) | (raw & 0xff000000u);
    } else {
        let row = id.y * p.w;
        let last = i32(p.w) - 1;
        let x = i32(id.x);
        let r = byte(src[row + u32(clamp(x - p.sr, 0, last))], 0u);
        let g = byte(src[row + u32(clamp(x - p.sg, 0, last))], 1u);
        let b = byte(src[row + u32(clamp(x - p.sb, 0, last))], 2u);
        dst[i] = r | (g << 8u) | (b << 16u) | (raw & 0xff000000u);
    }
}
