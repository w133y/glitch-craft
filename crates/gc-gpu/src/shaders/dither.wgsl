// Knoll pattern dithering (parity with gc_algos::ordered::ordered_pick).
struct P { w: u32, h: u32, n: u32 }
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> src: array<u32>;
// rgb in 0..1, w — the colour's luma for sorting.
@group(0) @binding(2) var<storage, read> pal: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> thr: array<f32>;
@group(0) @binding(4) var<storage, read_write> dst: array<u32>;
// The palette in workgroup shared memory (up to 256 colours).
var<workgroup> wpal: array<vec4<f32>, 256>;

fn dist(c: vec3<f32>, q: vec3<f32>) -> f32 {
    let rm = (c.r + q.r) * 0.5;
    let d = c - q;
    return (2.0 + rm) * d.r * d.r + 4.0 * d.g * d.g + (3.0 - rm) * d.b * d.b;
}

fn nearest(c: vec3<f32>) -> u32 {
    var best = 0u;
    var bd = 3.4e38;
    for (var i = 0u; i < p.n; i++) {
        let d = dist(c, wpal[i].rgb);
        if (d < bd) {
            bd = d;
            best = i;
        }
    }
    return best;
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    for (var k = li; k < p.n; k += 256u) {
        wpal[k] = pal[k];
    }
    workgroupBarrier();
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    let px = unpack(src[i]);
    let c = px.rgb;
    var cand: array<u32, 16>;
    var err = vec3<f32>(0.0);
    for (var k = 0u; k < 16u; k++) {
        let idx = nearest(c + err);
        err += c - wpal[idx].rgb;
        cand[k] = idx;
    }
    // A stable insertion sort by luma (like the stable sort_by on the CPU).
    for (var a = 1u; a < 16u; a++) {
        let key = cand[a];
        var j = a;
        while (j > 0u && wpal[cand[j - 1u]].w > wpal[key].w) {
            cand[j] = cand[j - 1u];
            j--;
        }
        cand[j] = key;
    }
    let slot = min(u32(max(thr[i] * 16.0, 0.0)), 15u);
    dst[i] = pack(vec4<f32>(wpal[cand[slot]].rgb, px.a));
}
