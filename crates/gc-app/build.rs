//! Puts the icon into the Windows program, so that Explorer, the taskbar and shortcuts show it.
//!
//! The MSVC linker takes a compiled resource file as it is, and the format is a list of blocks,
//! so no resource compiler (and no crate for one) is needed.

use std::path::Path;

const ICO: &str = "../../packaging/icon/glitch-craft.ico";
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICO}");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let ico = std::fs::read(ICO).expect("packaging/icon/glitch-craft.ico");
    let out = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let res = Path::new(&out).join("icon.res");
    std::fs::write(&res, resources(&ico)).expect("write icon.res");
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// A .res file with the pictures of an .ico and the group that lists them.
fn resources(ico: &[u8]) -> Vec<u8> {
    let u16_at = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
    let count = u16_at(4);

    let mut res = Vec::new();
    block(&mut res, 0, 0, &[]); // every .res file starts with an empty block
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        // The entry of the .ico, with a resource number in place of the offset in the file.
        let entry = 6 + 16 * i as usize;
        let (size, at) = (u32_at(entry + 8), u32_at(entry + 12));
        block(&mut res, RT_ICON, i + 1, &ico[at..at + size]);
        group.extend_from_slice(&ico[entry..entry + 12]);
        group.extend_from_slice(&(i + 1).to_le_bytes());
    }
    block(&mut res, RT_GROUP_ICON, 1, &group);
    res
}

fn block(res: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    const HEADER: u32 = 32;
    const DISCARDABLE_PURE_MOVEABLE: u16 = 0x1030;
    const ENGLISH_US: u16 = 0x0409;
    let numbered = |id: u16| 0xFFFF_u32 | (id as u32) << 16;
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&HEADER.to_le_bytes());
    res.extend_from_slice(&numbered(kind).to_le_bytes());
    res.extend_from_slice(&numbered(name).to_le_bytes());
    res.extend_from_slice(&0_u32.to_le_bytes()); // version of the data
    let (flags, language) = match kind {
        0 => (0, 0),
        _ => (DISCARDABLE_PURE_MOVEABLE, ENGLISH_US),
    };
    res.extend_from_slice(&flags.to_le_bytes());
    res.extend_from_slice(&language.to_le_bytes());
    res.extend_from_slice(&[0; 8]); // version and characteristics
    res.extend_from_slice(data);
    res.resize(res.len().next_multiple_of(4), 0);
}
