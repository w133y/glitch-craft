// Shared functions for all kernels.
fn unpack(v: u32) -> vec4<f32> {
    return unpack4x8unorm(v);
}

fn pack(c: vec4<f32>) -> u32 {
    return pack4x8unorm(c);
}

fn luma(c: vec3<f32>) -> f32 {
    return 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
}
