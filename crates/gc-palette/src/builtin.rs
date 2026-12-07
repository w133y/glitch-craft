use crate::{Palette, Rgb};
use std::sync::OnceLock;

/// (назва, категорія, кольори). Усі палітри — власні для Glitch Craft.
const TABLE: &[(&str, &str, &str)] = &[
    // Grayscale
    ("1-Bit", "Grayscale", "#000000 #ffffff"),
    ("Gray 4", "Grayscale", "#000000 #555555 #aaaaaa #ffffff"),
    (
        "Gray 8",
        "Grayscale",
        "#000000 #242424 #494949 #6d6d6d #929292 #b6b6b6 #dbdbdb #ffffff",
    ),
    (
        "Gray 16",
        "Grayscale",
        "#000000 #111111 #222222 #333333 #444444 #555555 #666666 #777777 #888888 #999999 #aaaaaa #bbbbbb #cccccc #dddddd #eeeeee #ffffff",
    ),
    ("Paper & Ink", "Grayscale", "#1b1b1f #f2efe6"),
    // Mono
    ("Green Phosphor", "Mono", "#0a1a0a #1f5f1f #3fbf3f #9fff9f"),
    ("Amber Terminal", "Mono", "#1a0f00 #7a4a00 #d98c00 #ffd27f"),
    ("Blueprint", "Mono", "#0b2a5b #1d4f91 #7fa7d9 #e8f1ff"),
    ("Ice Phosphor", "Mono", "#001018 #00607a #30c8e8 #c8f8ff"),
    ("Sepia Print", "Mono", "#2b1d14 #6b4c35 #b08e6b #efe0c8"),
    ("Pea LCD", "Mono", "#1c2b16 #41592a #8da64a #c7d68a"),
    // Retro
    ("Cyan Magenta 4", "Retro", "#000000 #55ffff #ff55ff #ffffff"),
    ("Warm 4", "Retro", "#000000 #55ff55 #ff5555 #ffff55"),
    (
        "8 Primaries",
        "Retro",
        "#000000 #ff0000 #00ff00 #0000ff #ffff00 #00ffff #ff00ff #ffffff",
    ),
    (
        "16 Classic",
        "Retro",
        "#000000 #0000aa #00aa00 #00aaaa #aa0000 #aa00aa #aa5500 #aaaaaa #555555 #5555ff #55ff55 #55ffff #ff5555 #ff55ff #ffff55 #ffffff",
    ),
    // Print
    ("CMYK", "Print", "#00ffff #ff00ff #ffff00 #000000 #ffffff"),
    ("Riso Pink Blue", "Print", "#f2efe6 #ff48b0 #0078bf #1d1d1d"),
    (
        "Riso Fluo",
        "Print",
        "#f5f0e8 #ff7477 #ffe800 #00a95c #1f1f2e",
    ),
    ("Newsprint", "Print", "#e9e4d4 #a39e8f #4d4a43 #151412"),
    // Neon
    (
        "Synthwave",
        "Neon",
        "#1a0933 #5b1a87 #ff2a6d #ff9e3b #05d9e8 #d1f7ff",
    ),
    ("Cyber Lime", "Neon", "#0d0d0d #1e3b1e #39ff14 #eaffd0"),
    ("Hot Magenta", "Neon", "#120012 #6a0d5f #ff00a8 #ffb3ec"),
    (
        "Laser Grid",
        "Neon",
        "#000814 #001d3d #ff006e #fb5607 #ffbe0b #3a86ff",
    ),
    (
        "Toxic Glow",
        "Neon",
        "#0b0f0a #2d3a1f #7cff00 #d4ff7a #fdfff5",
    ),
    (
        "Ultraviolet",
        "Neon",
        "#0e0420 #3c096c #7b2cbf #c77dff #e0aaff",
    ),
    (
        "Acid Rain",
        "Neon",
        "#0a0a0a #1fff8b #ff3df2 #fff01f #3df0ff",
    ),
    (
        "Hot Plasma",
        "Neon",
        "#0d0887 #6a00a8 #b12a90 #e16462 #fca636 #f0f921",
    ),
    (
        "Vapor Mall",
        "Neon",
        "#2b1055 #7597de #ff71ce #01cdfe #05ffa1 #fffb96",
    ),
    (
        "Night Drive",
        "Neon",
        "#07070f #241e4e #960e5a #e43f6f #f9c80e",
    ),
    // Pastel
    (
        "Cotton Candy",
        "Pastel",
        "#4a4a6a #e6ccff #fde2ff #ffd6e8 #c3f0ff #ffffff",
    ),
    ("Mint Cream", "Pastel", "#2f4f4f #98d7c2 #d8f3e7 #fff8e7"),
    ("Peach Fuzz", "Pastel", "#3d2a2a #f4a582 #ffd7ba #fff1e6"),
    ("Lilac", "Pastel", "#2e2440 #8e7cc3 #c9b8f0 #f3eefd"),
    (
        "Sorbet",
        "Pastel",
        "#3a2e39 #ff8c94 #ffaaa6 #ffd3b5 #dcedc2 #a8e6ce",
    ),
    ("Baby Blue", "Pastel", "#1d2b3a #7fb7e0 #bfe2ff #f4fbff"),
    ("Lemon Chiffon", "Pastel", "#3b3a24 #e8d26e #fff3a8 #fffdf0"),
    ("Dusty Rose", "Pastel", "#3b2730 #b07d8b #e3b7c0 #f8ebee"),
    // Nature
    (
        "Forest Floor",
        "Nature",
        "#1b2414 #3e5228 #6f8f3a #b8c97a #efe9d0",
    ),
    (
        "Deep Ocean",
        "Nature",
        "#020c1b #0a3d62 #1e6f9f #60a3d9 #caf0f8",
    ),
    (
        "Desert Dusk",
        "Nature",
        "#2d1e2f #7a3b45 #d17a52 #f2b880 #fbe4c4",
    ),
    ("Moss", "Nature", "#141a12 #2f3d22 #5c7a35 #a3b86c"),
    (
        "Autumn Leaf",
        "Nature",
        "#2a120a #7b2d0f #c4561a #e89b2f #f6d38a",
    ),
    ("Glacier", "Nature", "#0f1c2e #3c6e8f #9fd3e6 #f0fbff"),
    (
        "Volcanic",
        "Nature",
        "#0d0a0b #3d0c02 #9c1c03 #ff5e00 #ffc300",
    ),
    (
        "Lagoon",
        "Nature",
        "#06302f #0e7c7b #17bebb #d4f4dd #fefae0",
    ),
    (
        "Coral Reef",
        "Nature",
        "#1b263b #43aa8b #ff6f59 #ffb5a7 #f7ede2",
    ),
    (
        "Meadow",
        "Nature",
        "#233d1f #5b8c2a #a7c957 #e9c46a #f2e8cf",
    ),
    // Warm
    ("Ember", "Warm", "#100604 #4a1208 #a8320f #ef7a21 #ffd28a"),
    (
        "Rust Belt",
        "Warm",
        "#1e1512 #5a2e1c #9c4a24 #d98446 #f0c9a0",
    ),
    (
        "Blood Moon",
        "Warm",
        "#0a0000 #3d0000 #8b0000 #d62828 #f77f00",
    ),
    (
        "Sunset Strip",
        "Warm",
        "#2b0f3a #8c1c5a #e0475b #ff8c42 #ffd166",
    ),
    (
        "Brick & Mortar",
        "Warm",
        "#2a1b17 #7a3324 #b5543a #d9b8a0 #f2ede6",
    ),
    ("Honey", "Warm", "#2b1d0e #8a5a19 #d9a22b #f5d76e #fff6d6"),
    // Cool
    (
        "Arctic Night",
        "Cool",
        "#0b0c1a #1b2a49 #3e5c8a #8fb3de #e6f0ff",
    ),
    (
        "Teal Fog",
        "Cool",
        "#0f2027 #203a43 #2c5364 #7fb3b0 #e0f2f1",
    ),
    ("Steel", "Cool", "#16191d #3a4048 #6c7682 #aab3bd #e9edf1"),
    (
        "Deep Space",
        "Cool",
        "#05010f #1a0b3b #3a1c71 #5c3c92 #d76d77 #ffaf7b",
    ),
    ("Cobalt", "Cool", "#001233 #023e8a #0353a4 #4895ef #caf0f8"),
    (
        "Mint Ice",
        "Cool",
        "#0b2027 #116466 #40a798 #b8f2e6 #f4fffd",
    ),
    // Duotone
    ("Black & Red", "Duotone", "#0a0a0a #e63946"),
    ("Navy & Cream", "Duotone", "#14213d #fbf5e6"),
    ("Purple & Lime", "Duotone", "#2d0a4e #c6ff00"),
    ("Teal & Orange", "Duotone", "#004e64 #ff8c00"),
    ("Ink & Gold", "Duotone", "#101820 #f2aa4c"),
    ("Pink & Blue", "Duotone", "#ff3ea5 #00b4ff"),
    ("Forest & Bone", "Duotone", "#1e3d2f #efe6d2"),
    ("Plum & Peach", "Duotone", "#3c1642 #ffb997"),
    ("Black & Cyan", "Duotone", "#000000 #00f0ff"),
    ("Brown & Sand", "Duotone", "#3e2723 #e6c9a8"),
    ("Red & Cream", "Duotone", "#b8001f #fff4e0"),
    ("Blue & Yellow", "Duotone", "#0038a8 #ffd500"),
    // Tritone
    ("Ink Wash", "Tritone", "#0d0d0d #7a7a7a #f5f5f0"),
    ("Moonlight", "Tritone", "#0b1026 #4a5899 #e0e6ff"),
    ("Bruise", "Tritone", "#1a0f1f #6b2d5c #e0b1cb"),
    ("Infra", "Tritone", "#000000 #ff0040 #ffffff"),
    ("Sea Glass", "Tritone", "#0b3b3c #5fa8a0 #e8f6f1"),
    // Glitch
    (
        "VHS Bleed",
        "Glitch",
        "#0d0221 #0f084b #26408b #a6cfd5 #c2e7d9 #ff2079",
    ),
    (
        "Datamosh",
        "Glitch",
        "#000000 #00ff41 #ff00ff #0000ff #ffffff",
    ),
    (
        "Corrupted",
        "Glitch",
        "#1a1a1a #ff0055 #00ffcc #ffcc00 #3300ff",
    ),
    (
        "Thermal",
        "Glitch",
        "#000004 #3b0f70 #8c2981 #de4968 #fe9f6d #fcfdbf",
    ),
    ("X-Ray", "Glitch", "#000000 #1b3b4b #6fa3b3 #e6fbff"),
    (
        "Static",
        "Glitch",
        "#000000 #404040 #808080 #c0c0c0 #ffffff #00ff00",
    ),
];

fn levels(name: &str, n: u32) -> Palette {
    let step = |i: u32| (i * 255 / (n - 1)) as u8;
    let mut colors = Vec::new();
    for r in 0..n {
        for g in 0..n {
            for b in 0..n {
                colors.push(Rgb(step(r), step(g), step(b)));
            }
        }
    }
    Palette::new(name, "Retro", colors)
}

pub fn builtin() -> &'static [Palette] {
    static ALL: OnceLock<Vec<Palette>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut v: Vec<Palette> = TABLE
            .iter()
            .map(|(n, c, h)| Palette::from_hex_list(n, c, h))
            .collect();
        v.push(levels("RGB 27", 3));
        v.push(levels("RGB 64", 4));
        v
    })
}

pub fn find_builtin(name: &str) -> Option<&'static Palette> {
    builtin().iter().find(|p| p.name == name)
}
