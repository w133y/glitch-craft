//! Дамп blue-noise матриці (тайл 4×4, збільшено ×4) для візуальної перевірки.
fn main() {
    let m = gc_algos::ordered::blue_noise_32();
    let img = image::GrayImage::from_fn(128 * 4, 128 * 4, |x, y| {
        let (u, v) = ((x / 4) % 32, (y / 4) % 32);
        image::Luma([(m[(v * 32 + u) as usize] * 255.0) as u8])
    });
    img.save(std::env::args().nth(1).unwrap()).unwrap();
}
