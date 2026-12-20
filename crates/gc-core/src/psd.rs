//! Reading Photoshop documents (.psd, and the large-document .psb).
//!
//! The pixel layers become picture layers, with their groups, masks, blend modes, opacity,
//! visibility and clipping. A file without layers opens as its flattened picture. Layers that
//! have no pixels of their own (adjustments, fills) and layer effects are not read; they are
//! listed in the warnings. RGB, greyscale and CMYK at 8, 16 or 32 bits per channel, raw, RLE
//! or ZIP-compressed.
use crate::{BlendMode, Document, Image, ImageLayer, Layer, LayerKind, Mask};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct PsdError(String);

fn err<T>(m: impl Into<String>) -> Result<T, PsdError> {
    Err(PsdError(m.into()))
}

/// A .psd or .psb file by its extension.
pub fn is_psd_path(p: &std::path::Path) -> bool {
    p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("psd") || e.eq_ignore_ascii_case("psb"))
}

/// Read a Photoshop document from a file.
pub fn open(p: &std::path::Path) -> Result<(Document, Vec<String>), PsdError> {
    let bytes = std::fs::read(p).map_err(|e| PsdError(e.to_string()))?;
    load(&bytes)
}

/// The biggest side accepted (as for any picture opened in the app).
const MAX_SIDE: u32 = 30_000;

/// A big-endian reader over a slice.
#[derive(Clone)]
struct R<'a> {
    b: &'a [u8],
    p: usize,
    /// A .psb: some lengths take 8 bytes.
    big: bool,
}

impl<'a> R<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], PsdError> {
        let end = self.p.checked_add(n).filter(|&e| e <= self.b.len());
        let Some(end) = end else {
            return err("the file ends too early");
        };
        let s = &self.b[self.p..end];
        self.p = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, PsdError> {
        Ok(self.bytes(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, PsdError> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn i16(&mut self) -> Result<i16, PsdError> {
        Ok(self.u16()? as i16)
    }
    fn u32(&mut self) -> Result<u32, PsdError> {
        let b = self.bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Result<i32, PsdError> {
        Ok(self.u32()? as i32)
    }
    fn u64(&mut self) -> Result<u64, PsdError> {
        let b = self.bytes(8)?;
        Ok(u64::from_be_bytes(b.try_into().expect("8 bytes")))
    }
    /// A section length: 4 bytes, 8 in a .psb.
    fn len(&mut self) -> Result<usize, PsdError> {
        let v = if self.big {
            self.u64()?
        } else {
            self.u32()? as u64
        };
        usize::try_from(v).or_else(|_| err("a section is too long"))
    }
    /// The next `n` bytes as a reader of their own.
    fn sub(&mut self, n: usize) -> Result<R<'a>, PsdError> {
        Ok(R {
            b: self.bytes(n)?,
            p: 0,
            big: self.big,
        })
    }
    fn left(&self) -> usize {
        self.b.len() - self.p
    }
}

/// The colour layout of the file.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Gray,
    Rgb,
    Cmyk,
}

#[derive(Clone, Copy)]
struct Header {
    width: u32,
    height: u32,
    depth: u16,
    mode: Mode,
    channels: u16,
}

/// A rectangle: top, left, bottom, right.
#[derive(Clone, Copy, Default)]
struct Rect {
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
}

impl Rect {
    fn read(r: &mut R) -> Result<Rect, PsdError> {
        Ok(Rect {
            top: r.i32()?,
            left: r.i32()?,
            bottom: r.i32()?,
            right: r.i32()?,
        })
    }
    fn w(&self) -> u32 {
        (self.right as i64 - self.left as i64).clamp(0, MAX_SIDE as i64) as u32
    }
    fn h(&self) -> u32 {
        (self.bottom as i64 - self.top as i64).clamp(0, MAX_SIDE as i64) as u32
    }
}

/// A layer record before its pixels are read.
struct Record {
    rect: Rect,
    /// Channel id and the byte length of its data.
    channels: Vec<(i16, usize)>,
    blend: [u8; 4],
    opacity: u8,
    clipping: u8,
    flags: u8,
    /// The user mask: its rectangle, the colour outside it, its flags.
    mask: Option<(Rect, u8, u8)>,
    name: String,
    /// Section divider: 1, 2 — a group (open, closed), 3 — the group's bottom end.
    section: u32,
    /// The group's own blend mode from the section divider ("pass" — pass through).
    section_blend: Option<[u8; 4]>,
    fill_opacity: u8,
}

fn read_header(r: &mut R) -> Result<Header, PsdError> {
    if r.bytes(4)? != b"8BPS" {
        return err("not a Photoshop document");
    }
    let version = r.u16()?;
    r.big = match version {
        1 => false,
        2 => true,
        _ => return err(format!("unknown Photoshop version {version}")),
    };
    r.bytes(6)?;
    let channels = r.u16()?;
    let height = r.u32()?;
    let width = r.u32()?;
    let depth = r.u16()?;
    let mode = match r.u16()? {
        1 => Mode::Gray,
        3 => Mode::Rgb,
        4 => Mode::Cmyk,
        0 => return err("bitmap (1-bit) Photoshop documents are not supported"),
        2 => return err("indexed-colour Photoshop documents are not supported"),
        m => return err(format!("Photoshop colour mode {m} is not supported")),
    };
    if !matches!(depth, 8 | 16 | 32) {
        return err(format!("{depth}-bit Photoshop documents are not supported"));
    }
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return err(format!("unsupported picture size {width} × {height}"));
    }
    Ok(Header {
        width,
        height,
        depth,
        mode,
        channels,
    })
}

/// PackBits: a run of literal bytes or a repeated byte.
fn unpack_bits(src: &[u8], out: &mut Vec<u8>, want: usize) {
    let mut i = 0;
    let start = out.len();
    while i < src.len() && out.len() - start < want {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let k = n as usize + 1;
            let end = (i + k).min(src.len());
            out.extend_from_slice(&src[i..end]);
            i = end;
        } else if n != -128 {
            let k = (1 - n as i32) as usize;
            if let Some(&v) = src.get(i) {
                out.extend(std::iter::repeat_n(v, k));
            }
            i += 1;
        }
    }
    out.resize(start + want, 0);
}

/// Undo the ZIP "prediction": each sample is stored as the difference to the one before it.
fn unpredict(data: &mut [u8], w: usize, depth: u16) {
    let row = w * depth as usize / 8;
    if row == 0 {
        return;
    }
    for line in data.chunks_mut(row) {
        match depth {
            8 => {
                for i in 1..line.len() {
                    line[i] = line[i].wrapping_add(line[i - 1]);
                }
            }
            16 => {
                let mut prev = 0u16;
                for s in line.as_chunks_mut::<2>().0 {
                    let v = u16::from_be_bytes(*s).wrapping_add(prev);
                    *s = v.to_be_bytes();
                    prev = v;
                }
            }
            _ => {
                // 32 bits: bytewise deltas over the whole row, the bytes of each sample split
                // into four planes (all first bytes, then all second bytes…).
                for i in 1..line.len() {
                    line[i] = line[i].wrapping_add(line[i - 1]);
                }
                let n = line.len() / 4;
                let planes = line.to_vec();
                for k in 0..n {
                    for b in 0..4 {
                        line[k * 4 + b] = planes[b * n + k];
                    }
                }
            }
        }
    }
}

/// One channel's samples as 8-bit values, `w × h`, from its compressed data.
fn channel(
    data: &[u8],
    compression: u16,
    w: u32,
    h: u32,
    depth: u16,
    big: bool,
) -> Result<Vec<u8>, PsdError> {
    let (w_us, h_us) = (w as usize, h as usize);
    let row = w_us * depth as usize / 8;
    let size = row * h_us;
    let raw = match compression {
        0 => {
            let mut v = data[..size.min(data.len())].to_vec();
            v.resize(size, 0);
            v
        }
        1 => {
            let mut r = R { b: data, p: 0, big };
            let mut counts = Vec::with_capacity(h_us);
            for _ in 0..h_us {
                counts.push(if big {
                    r.u32()? as usize
                } else {
                    r.u16()? as usize
                });
            }
            let mut out = Vec::with_capacity(size);
            for c in counts {
                let n = c.min(r.left());
                unpack_bits(r.bytes(n)?, &mut out, row);
            }
            out
        }
        2 | 3 => {
            use std::io::Read;
            let mut out = Vec::with_capacity(size);
            flate2::read::ZlibDecoder::new(data)
                .take(size as u64)
                .read_to_end(&mut out)
                .or_else(|e| err(format!("damaged ZIP data: {e}")))?;
            out.resize(size, 0);
            if compression == 3 {
                unpredict(&mut out, w_us, depth);
            }
            out
        }
        c => return err(format!("unknown compression {c}")),
    };
    Ok(to8(&raw, depth))
}

/// Samples of any depth to 8 bits.
fn to8(raw: &[u8], depth: u16) -> Vec<u8> {
    match depth {
        8 => raw.to_vec(),
        16 => raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|s| ((u16::from_be_bytes(*s) as u32 * 255 + 32767) / 65535) as u8)
            .collect(),
        _ => raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|s| {
                // 32-bit documents are linear light.
                let v = f32::from_be_bytes(*s).clamp(0.0, 1.0);
                let e = if v <= 0.003_130_8 {
                    v * 12.92
                } else {
                    1.055 * v.powf(1.0 / 2.4) - 0.055
                };
                (e * 255.0).round() as u8
            })
            .collect(),
    }
}

/// RGBA pixels from the channels by id (0, 1, 2… colour, -1 transparency).
fn compose(
    mode: Mode,
    w: u32,
    h: u32,
    get: impl Fn(i16) -> Option<Vec<u8>>,
    alpha: Option<Vec<u8>>,
) -> Image {
    let n = (w * h) as usize;
    let full = vec![255u8; n];
    let ch = |i: i16| get(i).unwrap_or_else(|| full.clone());
    let a = alpha.unwrap_or_else(|| full.clone());
    let mut img = Image::new(w, h);
    match mode {
        Mode::Gray => {
            let g = ch(0);
            for (i, p) in img.pixels_mut().enumerate() {
                p.0 = [g[i], g[i], g[i], a[i]];
            }
        }
        Mode::Rgb => {
            let (r, g, b) = (ch(0), ch(1), ch(2));
            for (i, p) in img.pixels_mut().enumerate() {
                p.0 = [r[i], g[i], b[i], a[i]];
            }
        }
        Mode::Cmyk => {
            // Photoshop stores CMYK inverted (0 — full ink). A plain conversion, no profile.
            let (c, m, y, k) = (ch(0), ch(1), ch(2), ch(3));
            for (i, p) in img.pixels_mut().enumerate() {
                let kk = k[i] as u32;
                let f = |v: u8| ((v as u32 * kk + 127) / 255) as u8;
                p.0 = [f(c[i]), f(m[i]), f(y[i]), a[i]];
            }
        }
    }
    img
}

fn colour_channels(mode: Mode) -> i16 {
    match mode {
        Mode::Gray => 1,
        Mode::Rgb => 3,
        Mode::Cmyk => 4,
    }
}

fn blend_mode(key: &[u8; 4]) -> Option<BlendMode> {
    Some(match key {
        b"norm" | b"pass" | b"diss" => BlendMode::Normal,
        b"mul " | b"lbrn" => BlendMode::Multiply,
        b"scrn" | b"lddg" => BlendMode::Screen,
        b"over" => BlendMode::Overlay,
        b"dark" | b"dkCl" => BlendMode::Darken,
        b"lite" | b"lgCl" => BlendMode::Lighten,
        b"div " => BlendMode::ColorDodge,
        b"idiv" => BlendMode::ColorBurn,
        b"hLit" | b"vLit" | b"lLit" | b"pLit" | b"hMix" => BlendMode::HardLight,
        b"sLit" => BlendMode::SoftLight,
        b"diff" => BlendMode::Difference,
        b"smud" | b"fsub" | b"fdiv" => BlendMode::Exclusion,
        b"hue " => BlendMode::Hue,
        b"sat " => BlendMode::Saturation,
        b"colr" => BlendMode::Color,
        b"lum " => BlendMode::Luminosity,
        _ => return None,
    })
}

/// Keys whose length takes 8 bytes in a .psb.
fn long_key(key: &[u8]) -> bool {
    matches!(
        key,
        b"LMsk"
            | b"Lr16"
            | b"Lr32"
            | b"Layr"
            | b"Mt16"
            | b"Mt32"
            | b"Mtrn"
            | b"Alph"
            | b"FMsk"
            | b"lnk2"
            | b"FEid"
            | b"FXid"
            | b"PxSD"
    )
}

/// Additional information blocks: key and data.
fn blocks<'a>(r: &mut R<'a>) -> Vec<([u8; 4], &'a [u8])> {
    let mut out = Vec::new();
    while r.left() >= 12 {
        let Ok(sig) = r.bytes(4) else { break };
        if sig != b"8BIM" && sig != b"8B64" {
            break;
        }
        let Ok(key) = r.bytes(4) else { break };
        let key: [u8; 4] = key.try_into().expect("4 bytes");
        let len = if r.big && long_key(&key) {
            r.u64().ok().and_then(|v| usize::try_from(v).ok())
        } else {
            r.u32().ok().map(|v| v as usize)
        };
        let Some(len) = len else { break };
        let Ok(data) = r.bytes(len.min(r.left())) else {
            break;
        };
        out.push((key, data));
        // Blocks are padded to an even length.
        if len % 2 == 1 && r.left() > 0 && r.b[r.p] == 0 {
            r.p += 1;
        }
    }
    out
}

fn read_record(r: &mut R) -> Result<Record, PsdError> {
    let rect = Rect::read(r)?;
    let n = r.u16()? as usize;
    if n > 56 {
        return err("damaged layer record");
    }
    let mut channels = Vec::with_capacity(n);
    for _ in 0..n {
        let id = r.i16()?;
        let len = r.len()?;
        channels.push((id, len));
    }
    if r.bytes(4)? != b"8BIM" {
        return err("damaged layer record");
    }
    let blend: [u8; 4] = r.bytes(4)?.try_into().expect("4 bytes");
    let opacity = r.u8()?;
    let clipping = r.u8()?;
    let flags = r.u8()?;
    r.u8()?;
    let extra = r.u32()? as usize;
    let mut x = r.sub(extra)?;
    let mlen = x.u32()? as usize;
    let mask = if mlen >= 18 {
        let mut m = x.sub(mlen)?;
        let rect = Rect::read(&mut m)?;
        let default = m.u8()?;
        let flags = m.u8()?;
        Some((rect, default, flags))
    } else {
        x.bytes(mlen)?;
        None
    };
    let ranges = x.u32()? as usize;
    x.bytes(ranges)?;
    let nlen = x.u8()? as usize;
    let mut name = String::from_utf8_lossy(x.bytes(nlen)?).into_owned();
    // The name is padded to a multiple of 4 bytes, its length byte included.
    let pad = (4 - (nlen + 1) % 4) % 4;
    x.bytes(pad.min(x.left()))?;
    let mut section = 0;
    let mut section_blend = None;
    let mut fill_opacity = 255;
    for (key, data) in blocks(&mut x) {
        let mut d = R {
            b: data,
            p: 0,
            big: false,
        };
        match &key {
            b"luni" => {
                if let Ok(n) = d.u32() {
                    let units: Vec<u16> = (0..n.min(1024)).map_while(|_| d.u16().ok()).collect();
                    let s = String::from_utf16_lossy(&units);
                    name = s.trim_end_matches('\0').to_string();
                }
            }
            b"lsct" | b"lsdk" => {
                section = d.u32().unwrap_or(0);
                if d.left() >= 8 && d.bytes(4).is_ok_and(|s| s == b"8BIM") {
                    section_blend = d.bytes(4).ok().map(|k| k.try_into().expect("4 bytes"));
                }
            }
            b"iOpa" => fill_opacity = d.u8().unwrap_or(255),
            _ => {}
        }
    }
    Ok(Record {
        rect,
        channels,
        blend,
        opacity,
        clipping,
        flags,
        mask,
        name,
        section,
        section_blend,
        fill_opacity,
    })
}

/// The layers, bottom to top, nested in groups.
struct Builder {
    doc: Document,
    /// The open groups: their children so far.
    stack: Vec<Vec<Layer>>,
    skipped: usize,
}

impl Builder {
    fn push(&mut self, l: Layer) {
        match self.stack.last_mut() {
            Some(top) => top.push(l),
            None => self.doc.layers.push(l),
        }
    }
}

/// The layer info section: the records, then the pixels of every channel.
fn read_layers(
    r: &mut R,
    hd: Header,
    b: &mut Builder,
    warnings: &mut Vec<String>,
) -> Result<(), PsdError> {
    let count = r.i16()?.unsigned_abs() as usize;
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        records.push(read_record(r)?);
    }
    let colours = colour_channels(hd.mode);
    for rec in records {
        // The pixels of each channel follow in record order.
        let mut chans: Vec<(i16, Vec<u8>)> = Vec::new();
        for &(id, len) in &rec.channels {
            let mut c = r.sub(len.min(r.left()))?;
            if len < 2 {
                continue;
            }
            let compression = c.u16()?;
            let (w, h) = match id {
                -2 => rec.mask.map_or((0, 0), |m| (m.0.w(), m.0.h())),
                -3 => continue,
                _ => (rec.rect.w(), rec.rect.h()),
            };
            if w == 0 || h == 0 {
                continue;
            }
            let data = &c.b[c.p..];
            match channel(data, compression, w, h, hd.depth, r.big) {
                Ok(v) => chans.push((id, v)),
                Err(e) => warnings.push(format!("«{}»: {e}", rec.name)),
            }
        }
        let opacity = rec.opacity as f32 / 255.0;
        let visible = rec.flags & 2 == 0;
        match rec.section {
            3 => {
                b.stack.push(Vec::new());
                continue;
            }
            1 | 2 => {
                let children = b.stack.pop().unwrap_or_default();
                let key = rec.section_blend.unwrap_or(rec.blend);
                let id = b.doc.alloc_id();
                let mut g = Layer::new(
                    id,
                    &rec.name,
                    LayerKind::Group {
                        children,
                        isolated: &key != b"pass",
                    },
                );
                g.blend = blend_mode(&key).unwrap_or_default();
                g.opacity = opacity;
                g.visible = visible;
                b.push(g);
                continue;
            }
            _ => {}
        }
        let (w, h) = (rec.rect.w(), rec.rect.h());
        let has_colour = chans.iter().any(|(id, _)| (0..colours).contains(id));
        if w == 0 || h == 0 || !has_colour {
            b.skipped += 1;
            continue;
        }
        let take = |id: i16| chans.iter().find(|c| c.0 == id).map(|c| c.1.clone());
        let image = compose(hd.mode, w, h, take, take(-1));
        let id = b.doc.alloc_id();
        let mut l = Layer::new(
            id,
            &rec.name,
            LayerKind::Image(ImageLayer {
                image: image.into(),
                x: rec.rect.left,
                y: rec.rect.top,
                frame: None,
                round: 0.0,
            }),
        );
        l.blend = blend_mode(&rec.blend).unwrap_or_else(|| {
            let k = String::from_utf8_lossy(&rec.blend).trim().to_string();
            warnings.push(format!("«{}»: blend mode “{k}” → Normal", rec.name));
            BlendMode::Normal
        });
        l.opacity = opacity * rec.fill_opacity as f32 / 255.0;
        l.visible = visible;
        l.clip = rec.clipping == 1;
        // The user mask (unless turned off): its rectangle, the default colour elsewhere.
        if let (Some((mr, default, flags)), Some(m)) = (rec.mask, take(-2))
            && flags & 2 == 0
        {
            l.mask = Some(doc_mask(hd, mr, default, &m));
        }
        b.push(l);
    }
    Ok(())
}

/// A document-sized mask from a mask channel in rectangle `mr`.
fn doc_mask(hd: Header, mr: Rect, default: u8, m: &[u8]) -> Mask {
    let (w, h) = (hd.width, hd.height);
    let mut data = vec![default; (w * h) as usize];
    let mw = mr.w() as i64;
    for (i, v) in m.iter().enumerate() {
        let (x, y) = (
            mr.left as i64 + i as i64 % mw,
            mr.top as i64 + i as i64 / mw,
        );
        if x >= 0 && y >= 0 && x < w as i64 && y < h as i64 {
            data[(y * w as i64 + x) as usize] = *v;
        }
    }
    Mask {
        width: w,
        height: h,
        data: data.into(),
    }
}

/// The flattened picture at the end of the file.
fn composite(r: &mut R, hd: Header) -> Result<Image, PsdError> {
    let compression = r.u16()?;
    let (w, h) = (hd.width, hd.height);
    let n = hd.channels as usize;
    let colours = colour_channels(hd.mode) as usize;
    let row = w as usize * hd.depth as usize / 8;
    let mut planes: Vec<Vec<u8>> = Vec::new();
    match compression {
        1 => {
            let mut counts = Vec::with_capacity(n * h as usize);
            for _ in 0..n * h as usize {
                counts.push(if r.big {
                    r.u32()? as usize
                } else {
                    r.u16()? as usize
                });
            }
            for c in 0..n.min(colours + 1) {
                let mut out = Vec::with_capacity(row * h as usize);
                for k in 0..h as usize {
                    let len = counts[c * h as usize + k].min(r.left());
                    unpack_bits(r.bytes(len)?, &mut out, row);
                }
                planes.push(to8(&out, hd.depth));
            }
        }
        0 => {
            for _ in 0..n.min(colours + 1) {
                let len = (row * h as usize).min(r.left());
                let mut v = r.bytes(len)?.to_vec();
                v.resize(row * h as usize, 0);
                planes.push(to8(&v, hd.depth));
            }
        }
        c => {
            let rest = &r.b[r.p..];
            let all = channel(rest, c, w, h * n as u32, hd.depth, r.big)?;
            let per = (w * h) as usize;
            planes = all
                .chunks(per)
                .take(colours + 1)
                .map(<[u8]>::to_vec)
                .collect();
        }
    }
    if planes.len() < colours {
        return err("the flattened picture is incomplete");
    }
    let alpha = planes.get(colours).cloned().filter(|_| n > colours);
    Ok(compose(
        hd.mode,
        w,
        h,
        |i| planes.get(i as usize).cloned(),
        alpha,
    ))
}

/// Read a Photoshop document: the document and warnings about what was left out.
pub fn load(bytes: &[u8]) -> Result<(Document, Vec<String>), PsdError> {
    let mut r = R {
        b: bytes,
        p: 0,
        big: false,
    };
    let hd = read_header(&mut r)?;
    let cm = r.u32()? as usize;
    r.bytes(cm)?;
    let res = r.u32()? as usize;
    r.bytes(res)?;
    let mut warnings = Vec::new();
    let lm = r.len()?;
    let mut lr = r.sub(lm.min(r.left()))?;
    let canvas = Image::new(hd.width, hd.height);
    let mut b = Builder {
        doc: Document::new(canvas),
        stack: Vec::new(),
        skipped: 0,
    };
    if lm > 0 {
        let li = lr.len()?;
        let mut info = lr.sub(li.min(lr.left()))?;
        if li > 0 {
            read_layers(&mut info, hd, &mut b, &mut warnings)?;
        }
        // 16- and 32-bit documents keep their layers in a block after the global mask.
        if lr.left() >= 4 {
            let gm = lr.u32()? as usize;
            lr.bytes(gm.min(lr.left()))?;
        }
        if li == 0 {
            for (key, data) in blocks(&mut lr) {
                if matches!(&key, b"Lr16" | b"Lr32" | b"Layr") {
                    let mut d = R {
                        b: data,
                        p: 0,
                        big: r.big,
                    };
                    read_layers(&mut d, hd, &mut b, &mut warnings)?;
                    break;
                }
            }
        }
    }
    // Groups left open by a damaged file: their layers still count.
    while let Some(children) = b.stack.pop() {
        for l in children {
            b.push(l);
        }
    }
    if b.skipped > 0 {
        warnings.push(format!(
            "{} layer(s) without pixels (adjustments, fills) were left out",
            b.skipped
        ));
    }
    let has_pixels = |ls: &[Layer]| {
        fn any(ls: &[Layer]) -> bool {
            ls.iter().any(|l| match &l.kind {
                LayerKind::Group { children, .. } => any(children),
                _ => true,
            })
        }
        any(ls)
    };
    if !has_pixels(&b.doc.layers) {
        let img = composite(&mut r, hd)?;
        let doc = Document::new(img);
        return Ok((doc, warnings));
    }
    Ok((b.doc, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny writer for test documents.
    #[derive(Default)]
    struct W(Vec<u8>);
    impl W {
        fn u8(&mut self, v: u8) -> &mut Self {
            self.0.push(v);
            self
        }
        fn u16(&mut self, v: u16) -> &mut Self {
            self.0.extend_from_slice(&v.to_be_bytes());
            self
        }
        fn u32(&mut self, v: u32) -> &mut Self {
            self.0.extend_from_slice(&v.to_be_bytes());
            self
        }
        fn raw(&mut self, v: &[u8]) -> &mut Self {
            self.0.extend_from_slice(v);
            self
        }
    }

    fn header(w: &mut W, width: u32, height: u32, channels: u16) {
        w.raw(b"8BPS").u16(1).raw(&[0; 6]).u16(channels);
        w.u32(height).u32(width).u16(8).u16(3);
        w.u32(0).u32(0);
    }

    /// A layer record with raw channels (-1, 0, 1, 2) and an optional section divider.
    fn record(w: &mut W, rect: [i32; 4], name: &str, blend: &[u8; 4], opacity: u8, section: u32) {
        for v in rect {
            w.u32(v as u32);
        }
        let n = ((rect[2] - rect[0]) * (rect[3] - rect[1])) as u32;
        w.u16(4);
        for id in [-1i16, 0, 1, 2] {
            w.u16(id as u16).u32(2 + n);
        }
        w.raw(b"8BIM").raw(blend).u8(opacity).u8(0).u8(0).u8(0);
        let mut x = W::default();
        x.u32(0).u32(0);
        let nb = name.as_bytes();
        x.u8(nb.len() as u8).raw(nb);
        let pad = (4 - (nb.len() + 1) % 4) % 4;
        x.raw(&vec![0; pad]);
        if section > 0 {
            x.raw(b"8BIMlsct").u32(4).u32(section);
        }
        w.u32(x.0.len() as u32).raw(&x.0);
    }

    fn pixels(w: &mut W, n: usize, rgba: [u8; 4]) {
        for c in [3, 0, 1, 2] {
            w.u16(0).raw(&vec![rgba[c]; n]);
        }
    }

    #[test]
    fn layers_groups_and_blend_modes() {
        let mut w = W::default();
        header(&mut w, 8, 6, 3);
        let mut li = W::default();
        li.u16(4);
        record(&mut li, [0, 0, 6, 8], "Background", b"norm", 255, 0);
        record(&mut li, [0, 0, 0, 0], "</Layer group>", b"norm", 255, 3);
        record(&mut li, [1, 2, 3, 5], "Spot", b"scrn", 128, 0);
        record(&mut li, [0, 0, 0, 0], "Group", b"pass", 255, 1);
        pixels(&mut li, 48, [10, 20, 30, 255]);
        for _ in 0..4 {
            li.u16(0);
        }
        pixels(&mut li, 6, [200, 0, 0, 255]);
        for _ in 0..4 {
            li.u16(0);
        }
        let mut lm = W::default();
        lm.u32(li.0.len() as u32).raw(&li.0).u32(0);
        w.u32(lm.0.len() as u32).raw(&lm.0);
        // A flattened picture is present too (unused: there are layers).
        w.u16(0).raw(&[0; 8 * 6 * 3]);
        let (doc, warnings) = load(&w.0).expect("reads");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!((doc.width, doc.height), (8, 6));
        assert_eq!(doc.layers.len(), 2);
        let LayerKind::Image(bg) = &doc.layers[0].kind else {
            panic!("background")
        };
        assert_eq!(bg.image.get_pixel(3, 3).0, [10, 20, 30, 255]);
        let g = &doc.layers[1];
        assert_eq!(g.name, "Group");
        let LayerKind::Group { children, isolated } = &g.kind else {
            panic!("group")
        };
        assert!(!isolated);
        let spot = &children[0];
        assert_eq!(spot.name, "Spot");
        assert_eq!(spot.blend, BlendMode::Screen);
        assert!((spot.opacity - 128.0 / 255.0).abs() < 1e-6);
        let LayerKind::Image(im) = &spot.kind else {
            panic!("spot")
        };
        assert_eq!(
            (im.x, im.y, im.image.width(), im.image.height()),
            (2, 1, 3, 2)
        );
        assert_eq!(im.image.get_pixel(0, 0).0, [200, 0, 0, 255]);
    }

    #[test]
    fn flattened_picture_with_rle() {
        let mut w = W::default();
        header(&mut w, 4, 2, 3);
        w.u32(0);
        w.u16(1);
        // Each row of each channel: a run of four equal bytes = two bytes of PackBits.
        for _ in 0..6 {
            w.u16(2);
        }
        for v in [255u8, 255, 0, 0, 0, 0] {
            w.u8((-3i8) as u8).u8(v);
        }
        let (doc, _) = load(&w.0).expect("reads");
        assert_eq!(doc.layers.len(), 0);
        assert_eq!(doc.source.get_pixel(3, 1).0, [255, 0, 0, 255]);
    }

    #[test]
    fn rejects_other_files_and_truncation() {
        assert!(load(b"\x89PNG\r\n").is_err());
        let mut w = W::default();
        header(&mut w, 4, 2, 3);
        w.u32(1000);
        assert!(load(&w.0).is_err());
    }

    #[test]
    fn packbits_and_prediction() {
        let mut out = Vec::new();
        unpack_bits(&[2, 1, 2, 3, 0xFE, 9, 0x80], &mut out, 6);
        assert_eq!(out, [1, 2, 3, 9, 9, 9]);
        let mut d = [5u8, 1, 1, 1];
        unpredict(&mut d, 4, 8);
        assert_eq!(d, [5, 6, 7, 8]);
    }
}
