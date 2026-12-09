//! Кеш готових кадрів відео: результат стеку шарів для кадру `k` за ключем ефектів.
//! Кадри стискаються без втрат: дизеринг з ≤ 256 кольорами — палітра й індекси по 1/2/4/8 біт,
//! інше — RGB (якщо альфа скрізь 255) або RGBA. Межа — байти; витісняються найдавніші.
use gc_core::{Document, Image, LayerKind};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Ключ стеку ефектів: шари (параметри, маски, картинки) і розмір кадру, без джерела.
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
    /// Індекси палітри, `bits` на піксель, рядки без вирівнювання.
    Indexed {
        bits: u8,
        palette: Vec<[u8; 4]>,
        data: Vec<u8>,
    },
    Rgb(Vec<u8>),
    Rgba(Vec<u8>),
}

/// Стиснутий кадр.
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
}

/// Палітра (≤ 256 кольорів) і індекс кольору в ній.
struct Palette {
    colors: Vec<[u8; 4]>,
    index: HashMap<u32, u8>,
}

/// Палітра зображення, якщо кольорів ≤ 256.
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
    /// Повна роздільність (а не зменшений preview відтворення).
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

/// Спільний між потоками кеш кадрів з межею в байтах.
#[derive(Default)]
pub struct FrameCache {
    inner: Mutex<Inner>,
}

impl FrameCache {
    pub fn new(limit_bytes: usize) -> Self {
        Self {
            inner: Mutex::new(Inner {
                limit: limit_bytes,
                ..Default::default()
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Кадр `frame` для стеку `fx`; `need_full` — лише повна роздільність.
    /// Повертає зображення і чи воно повної роздільності.
    pub fn get(&self, fx: &FxKey, frame: u64, need_full: bool) -> Option<(Image, bool)> {
        let packed = {
            let mut g = self.lock();
            g.tick += 1;
            let tick = g.tick;
            let s = g.map.get_mut(&(*fx, frame))?;
            if need_full && !s.full {
                return None;
            }
            s.tick = tick;
            (s.packed.clone(), s.full)
        };
        Some((unpack(&packed.0), packed.1))
    }

    pub fn contains(&self, fx: &FxKey, frame: u64, need_full: bool) -> bool {
        self.lock()
            .map
            .get(&(*fx, frame))
            .is_some_and(|s| s.full || !need_full)
    }

    /// Додати кадр (стискання — поза блокуванням). Preview не замінює повну роздільність.
    pub fn insert(&self, fx: FxKey, frame: u64, img: &Image, full: bool) {
        if !full && self.contains(&fx, frame, true) {
            return;
        }
        let packed = Arc::new(pack(img));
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

    /// Кадри стеку `fx`, що є в кеші (з позначкою повної роздільності).
    pub fn frames(&self, fx: &FxKey) -> Vec<(u64, bool)> {
        let mut v: Vec<(u64, bool)> = self
            .lock()
            .map
            .iter()
            .filter(|((f, _), _)| f == fx)
            .map(|((_, k), s)| (*k, s.full))
            .collect();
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
