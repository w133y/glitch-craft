//! The ready video frame cache: the layer stack result for frame `k` by the effect key.
//! Frames are compressed losslessly: dithering with ≤ 256 colours — a palette and 1/2/4/8-bit indices,
//! the rest — RGB (if alpha is 255 everywhere) or RGBA. The limit is in bytes; the oldest are evicted.
use crate::disk::DiskCache;
use gc_core::{Document, Image, LayerKind};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The effect stack key: layers (parameters, masks, pictures) and the frame size, without the source.
pub type FxKey = [u8; 32];

pub fn fx_key(doc: &Document) -> FxKey {
    let mut h = blake3::Hasher::new();
    h.update(&doc.width.to_le_bytes());
    h.update(&doc.height.to_le_bytes());
    h.update(&serde_json::to_vec(&doc.layers).unwrap_or_default());
    doc.walk(&mut |l| {
        h.update(&l.id.to_le_bytes());
        if let LayerKind::Image(im) = &l.kind {
            h.update(&[1]);
            h.update(&im.image.width().to_le_bytes());
            h.update_rayon(im.image.as_raw());
        }
        if let Some(m) = &l.mask {
            h.update(&[2]);
            h.update_rayon(&m.data);
        }
    });
    *h.finalize().as_bytes()
}

enum Data {
    /// Palette indices, `bits` per pixel, rows without padding.
    Indexed {
        bits: u8,
        palette: Vec<[u8; 4]>,
        data: Vec<u8>,
    },
    Rgb(Vec<u8>),
    Rgba(Vec<u8>),
}

/// A compressed frame.
pub struct Packed {
    width: u32,
    height: u32,
    data: Data,
}

impl Packed {
    pub fn bytes(&self) -> usize {
        match &self.data {
            Data::Indexed { palette, data, .. } => data.len() + palette.len() * 4,
            Data::Rgb(d) | Data::Rgba(d) => d.len(),
        }
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Bytes for the disk: "GCF1" and the compressed (deflate) body.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity(self.bytes() + 16);
        raw.extend_from_slice(&self.width.to_le_bytes());
        raw.extend_from_slice(&self.height.to_le_bytes());
        match &self.data {
            Data::Indexed {
                bits,
                palette,
                data,
            } => {
                raw.extend_from_slice(&[0, *bits]);
                raw.extend_from_slice(&(palette.len() as u16).to_le_bytes());
                raw.extend(palette.iter().flatten());
                raw.extend_from_slice(data);
            }
            Data::Rgb(d) => {
                raw.push(1);
                raw.extend_from_slice(d);
            }
            Data::Rgba(d) => {
                raw.push(2);
                raw.extend_from_slice(d);
            }
        }
        let mut out = b"GCF1".to_vec();
        out.extend(miniz_oxide::deflate::compress_to_vec(&raw, 1));
        out
    }

    /// The inverse of [`Packed::encode`]; `None` — corrupt data.
    pub(crate) fn decode(b: &[u8]) -> Option<Self> {
        let body = b.strip_prefix(b"GCF1")?;
        let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(body, 1 << 30).ok()?;
        let u32_at = |i: usize| Some(u32::from_le_bytes(raw.get(i..i + 4)?.try_into().ok()?));
        let (width, height) = (u32_at(0)?, u32_at(4)?);
        let n = width as usize * height as usize;
        let rest = raw.get(9..)?;
        let data = match *raw.get(8)? {
            0 => {
                let bits = *rest.first()?;
                if !matches!(bits, 1 | 2 | 4 | 8) {
                    return None;
                }
                let len = u16::from_le_bytes(rest.get(1..3)?.try_into().ok()?) as usize;
                let pal = rest.get(3..3 + len * 4)?;
                let data = rest.get(3 + len * 4..)?.to_vec();
                if data.len() != n.div_ceil(8 / bits as usize) || len == 0 {
                    return None;
                }
                let palette: Vec<[u8; 4]> = pal.as_chunks::<4>().0.to_vec();
                let max = data
                    .iter()
                    .flat_map(|b| {
                        (0..8 / bits).map(move |i| (b >> (i * bits)) & ((1u16 << bits) - 1) as u8)
                    })
                    .max()
                    .unwrap_or(0);
                if max as usize >= palette.len() {
                    return None;
                }
                Data::Indexed {
                    bits,
                    palette,
                    data,
                }
            }
            1 if rest.len() == n * 3 => Data::Rgb(rest.to_vec()),
            2 if rest.len() == n * 4 => Data::Rgba(rest.to_vec()),
            _ => return None,
        };
        Some(Self {
            width,
            height,
            data,
        })
    }
}

/// The palette (≤ 256 colours) and the colour index in it.
struct Palette {
    colors: Vec<[u8; 4]>,
    index: HashMap<u32, u8>,
}

/// The image palette, if there are ≤ 256 colours.
fn palette_of(px: &[[u8; 4]]) -> Option<Palette> {
    let mut index: HashMap<u32, u8> = HashMap::new();
    let mut colors = Vec::new();
    let mut last = None;
    for p in px {
        let c = u32::from_le_bytes(*p);
        if last == Some(c) {
            continue;
        }
        last = Some(c);
        if let std::collections::hash_map::Entry::Vacant(e) = index.entry(c) {
            if colors.len() == 256 {
                return None;
            }
            e.insert(colors.len() as u8);
            colors.push(*p);
        }
    }
    Some(Palette { colors, index })
}

pub fn pack(img: &Image) -> Packed {
    let (width, height) = img.dimensions();
    let (px, _) = img.as_raw().as_chunks::<4>();
    let data = if let Some(Palette {
        colors: palette,
        index: map,
    }) = palette_of(px)
    {
        let bits: u8 = match palette.len() {
            0..=2 => 1,
            3..=4 => 2,
            5..=16 => 4,
            _ => 8,
        };
        let per = 8 / bits as usize;
        let n = (width * height) as usize;
        let mut data = vec![0u8; n.div_ceil(per)];
        let (mut last, mut idx) = (u32::MAX, 0u8);
        for (i, p) in px.iter().enumerate() {
            let c = u32::from_le_bytes(*p);
            if c != last {
                last = c;
                idx = map[&c];
            }
            data[i / per] |= idx << ((i % per) * bits as usize);
        }
        Data::Indexed {
            bits,
            palette,
            data,
        }
    } else if px.iter().all(|p| p[3] == 255) {
        Data::Rgb(px.iter().flat_map(|p| [p[0], p[1], p[2]]).collect())
    } else {
        Data::Rgba(img.as_raw().to_vec())
    };
    Packed {
        width,
        height,
        data,
    }
}

pub fn unpack(p: &Packed) -> Image {
    let n = (p.width * p.height) as usize;
    let raw = match &p.data {
        Data::Indexed {
            bits,
            palette,
            data,
        } => {
            let bits = *bits as usize;
            let per = 8 / bits;
            let mask = ((1u16 << bits) - 1) as u8;
            let mut out = Vec::with_capacity(n * 4);
            for i in 0..n {
                let k = (data[i / per] >> ((i % per) * bits)) & mask;
                out.extend_from_slice(&palette[k as usize]);
            }
            out
        }
        Data::Rgb(d) => d
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        Data::Rgba(d) => d.clone(),
    };
    Image::from_raw(p.width, p.height, raw).expect("packed size")
}

struct Slot {
    packed: Arc<Packed>,
    /// Full resolution (not a reduced playback preview).
    full: bool,
    tick: u64,
}

#[derive(Default)]
struct Inner {
    map: HashMap<(FxKey, u64), Slot>,
    used: usize,
    tick: u64,
    limit: usize,
}

/// A frame cache shared between threads with a byte limit; optionally with a second level on disk.
#[derive(Default)]
pub struct FrameCache {
    inner: Mutex<Inner>,
    disk: Mutex<Option<Arc<DiskCache>>>,
}

impl FrameCache {
    pub fn new(limit_bytes: usize) -> Self {
        Self {
            inner: Mutex::new(Inner {
                limit: limit_bytes,
                ..Default::default()
            }),
            disk: Mutex::new(None),
        }
    }

    /// The disk level (`None` — memory only).
    pub fn set_disk(&self, disk: Option<Arc<DiskCache>>) {
        *self.disk.lock().unwrap_or_else(|e| e.into_inner()) = disk;
    }

    pub fn disk(&self) -> Option<Arc<DiskCache>> {
        self.disk.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Frame `frame` for stack `fx`; `need_full` — full resolution only.
    /// Returns the image and whether it is full resolution.
    pub fn get(&self, fx: &FxKey, frame: u64, need_full: bool) -> Option<(Image, bool)> {
        let packed = {
            let mut g = self.lock();
            g.tick += 1;
            let tick = g.tick;
            match g.map.get_mut(&(*fx, frame)) {
                Some(s) if s.full || !need_full => {
                    s.tick = tick;
                    Some((s.packed.clone(), s.full))
                }
                _ => None,
            }
        };
        if let Some((p, full)) = packed {
            return Some((unpack(&p), full));
        }
        // From the disk (only full resolution is there) — and back into memory.
        let p = Arc::new(self.disk()?.get(fx, frame)?);
        let img = unpack(&p);
        self.insert_packed(*fx, frame, p, true);
        Some((img, true))
    }

    pub fn contains(&self, fx: &FxKey, frame: u64, need_full: bool) -> bool {
        self.lock()
            .map
            .get(&(*fx, frame))
            .is_some_and(|s| s.full || !need_full)
            || self.disk().is_some_and(|d| d.contains(fx, frame))
    }

    /// Add a frame (compression happens outside the lock). A preview does not replace full resolution.
    pub fn insert(&self, fx: FxKey, frame: u64, img: &Image, full: bool) {
        if !full && self.contains(&fx, frame, true) {
            return;
        }
        let packed = Arc::new(pack(img));
        if full && let Some(d) = self.disk() {
            d.put(fx, frame, packed.clone());
        }
        self.insert_packed(fx, frame, packed, full);
    }

    fn insert_packed(&self, fx: FxKey, frame: u64, packed: Arc<Packed>, full: bool) {
        let bytes = packed.bytes();
        let mut g = self.lock();
        if bytes > g.limit {
            return;
        }
        if let Some(old) = g.map.remove(&(fx, frame)) {
            g.used -= old.packed.bytes();
        }
        while g.used + bytes > g.limit {
            let Some(oldest) = g.map.iter().min_by_key(|(_, s)| s.tick).map(|(k, _)| *k) else {
                break;
            };
            let s = g.map.remove(&oldest).expect("present");
            g.used -= s.packed.bytes();
        }
        g.tick += 1;
        let tick = g.tick;
        g.used += bytes;
        g.map.insert((fx, frame), Slot { packed, full, tick });
    }

    /// The frames of stack `fx` that are in the cache (with the full resolution mark).
    pub fn frames(&self, fx: &FxKey) -> Vec<(u64, bool)> {
        let mut m: HashMap<u64, bool> = self
            .lock()
            .map
            .iter()
            .filter(|((f, _), _)| f == fx)
            .map(|((_, k), s)| (*k, s.full))
            .collect();
        if let Some(d) = self.disk() {
            m.extend(d.frames(fx).into_iter().map(|k| (k, true)));
        }
        let mut v: Vec<(u64, bool)> = m.into_iter().collect();
        v.sort_unstable();
        v
    }

    pub fn used(&self) -> usize {
        self.lock().used
    }

    pub fn limit(&self) -> usize {
        self.lock().limit
    }

    pub fn set_limit(&self, limit_bytes: usize) {
        let mut g = self.lock();
        g.limit = limit_bytes;
        while g.used > g.limit {
            let Some(oldest) = g.map.iter().min_by_key(|(_, s)| s.tick).map(|(k, _)| *k) else {
                break;
            };
            let s = g.map.remove(&oldest).expect("present");
            g.used -= s.packed.bytes();
        }
    }

    pub fn clear(&self) {
        let mut g = self.lock();
        g.map.clear();
        g.used = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{EffectInstance, Layer, Mask};

    fn roundtrip(img: &Image) -> usize {
        let p = pack(img);
        assert_eq!(&unpack(&p), img);
        p.bytes()
    }

    #[test]
    fn pack_is_lossless_and_small_for_few_colors() {
        let two = Image::from_fn(33, 7, |x, y| {
            image::Rgba(if (x + y) % 3 == 0 {
                [0, 0, 0, 255]
            } else {
                [250, 240, 10, 255]
            })
        });
        assert!(roundtrip(&two) <= 33 * 7 / 8 + 1 + 8);
        let sixteen = Image::from_fn(31, 9, |x, y| {
            image::Rgba([(x * 7 + y) as u8 % 16, 1, 2, 255])
        });
        assert!(roundtrip(&sixteen) <= 31 * 9 / 2 + 1 + 64);
        let many = Image::from_fn(40, 40, |x, y| image::Rgba([x as u8, y as u8, 7, 255]));
        assert_eq!(roundtrip(&many), 40 * 40 * 3);
        let alpha = Image::from_fn(40, 40, |x, y| image::Rgba([x as u8, y as u8, 7, x as u8]));
        assert_eq!(roundtrip(&alpha), 40 * 40 * 4);
    }

    #[test]
    fn cache_limits_bytes_and_prefers_full() {
        let c = FrameCache::new(3 * 64 * 64 * 3);
        let fx = [1u8; 32];
        let img = |v: u8| Image::from_fn(64, 64, |x, y| image::Rgba([x as u8, y as u8, v, 255]));
        for k in 0..5 {
            c.insert(fx, k, &img(k as u8), k != 2);
        }
        assert!(c.used() <= c.limit());
        assert_eq!(
            c.frames(&fx).iter().map(|f| f.0).collect::<Vec<_>>(),
            [2, 3, 4]
        );
        assert!(c.get(&fx, 2, true).is_none());
        assert_eq!(c.get(&fx, 2, false).unwrap().0, img(2));
        c.insert(fx, 2, &img(9), true);
        assert_eq!(c.get(&fx, 2, true).unwrap(), (img(9), true));
        c.insert(fx, 2, &img(5), false);
        assert_eq!(
            c.get(&fx, 2, false).unwrap().0,
            img(9),
            "preview never replaces full"
        );
    }

    #[test]
    fn disk_tier_serves_frames_after_ram_eviction() {
        let dir = std::env::temp_dir().join(format!("gc-tier-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = FrameCache::new(1 << 30);
        c.set_disk(Some(Arc::new(DiskCache::open(&dir, 1 << 30))));
        let fx = [3u8; 32];
        let im = Image::from_fn(40, 30, |x, y| image::Rgba([x as u8, y as u8, 7, 255]));
        c.insert(fx, 4, &im, true);
        c.insert(fx, 5, &im, false);
        c.disk().unwrap().flush();
        c.clear();
        assert!(c.contains(&fx, 4, true) && !c.contains(&fx, 5, false));
        assert_eq!(c.frames(&fx), vec![(4, true)]);
        assert_eq!(c.get(&fx, 4, true), Some((im.clone(), true)));
        assert!(c.used() > 0, "disk hit goes back to memory");
        // A new in-memory cache with the same disk (as after a restart).
        let c2 = FrameCache::new(1 << 30);
        c2.set_disk(Some(Arc::new(DiskCache::open(&dir, 1 << 30))));
        assert_eq!(c2.get(&fx, 4, true), Some((im, true)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn encode_roundtrips_every_kind() {
        let few = Image::from_fn(33, 7, |x, _| image::Rgba([(x % 3) as u8 * 100, 0, 0, 255]));
        let rgb = Image::from_fn(33, 7, |x, y| image::Rgba([x as u8, y as u8 * 9, 1, 255]));
        let rgba = Image::from_fn(33, 7, |x, y| image::Rgba([x as u8, y as u8, 1, x as u8]));
        for im in [few, rgb, rgba] {
            let e = pack(&im).encode();
            assert_eq!(unpack(&Packed::decode(&e).unwrap()), im);
            assert!(Packed::decode(&e[..e.len() / 2]).is_none());
        }
        assert!(Packed::decode(b"nope").is_none());
    }

    #[test]
    fn fx_key_ignores_source_but_sees_layers_and_masks() {
        let mut a = Document::new(Image::new(8, 8));
        let mut l = Layer::new(
            1,
            "x",
            LayerKind::Effect(Box::new(EffectInstance::new("atkinson"))),
        );
        l.mask = Some(Mask::filled(8, 8, 255));
        a.layers.push(l);
        let mut b = a.clone();
        b.source = Image::from_pixel(8, 8, image::Rgba([9, 9, 9, 255])).into();
        assert_eq!(fx_key(&a), fx_key(&b));
        b.layers[0].mask.as_mut().unwrap().set(1, 1, 0);
        assert_ne!(fx_key(&a), fx_key(&b));
    }
}
