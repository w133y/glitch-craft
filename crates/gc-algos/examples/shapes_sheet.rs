//! Icon sheet of all shapes: `cargo run -p gc-algos --example shapes_sheet -- out.png`.
use gc_algos::motion::shapes::{SHAPES, shape_icon};

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "shapes.png".into());
    let px = 96u32;
    let cols = 8u32;
    let rows = (SHAPES.len() as u32).div_ceil(cols);
    let mut img = image::RgbImage::new(cols * px, rows * px);
    for (i, s) in SHAPES.iter().enumerate() {
        let icon = shape_icon(s, px);
        let (ox, oy) = ((i as u32 % cols) * px, (i as u32 / cols) * px);
        for (k, c) in icon.iter().enumerate() {
            let v = (c * 255.0) as u8;
            img.put_pixel(
                ox + k as u32 % px,
                oy + k as u32 / px,
                image::Rgb([v, v / 3 + 40, 60]),
            );
        }
    }
    img.save(&out).unwrap();
    println!("{out}");
}
