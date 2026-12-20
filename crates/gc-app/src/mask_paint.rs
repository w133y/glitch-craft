//! Painting a layer mask with a brush. Within one stroke the opacity does not accumulate
//! (as in Photoshop): value = before + (target − before) · max(coverage) · strength.
use gc_core::Mask;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    /// Radius, document pixels.
    pub radius: f32,
    /// 0 — a soft edge, 1 — hard.
    pub hardness: f32,
    /// Strength (stroke opacity), 0..1.
    pub flow: f32,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            radius: 40.0,
            hardness: 0.6,
            flow: 1.0,
        }
    }
}

pub(crate) fn falloff(d: f32, hardness: f32) -> f32 {
    if d >= 1.0 {
        0.0
    } else if d <= hardness {
        1.0
    } else {
        let t = (1.0 - d) / (1.0 - hardness).max(1e-4);
        t * t * (3.0 - 2.0 * t)
    }
}

pub struct Stroke {
    pub before: Mask,
    cov: Vec<f32>,
    target: u8,
    brush: Brush,
    last: Option<[f32; 2]>,
    /// Selection 0–255: the brush acts only inside (soft edges — partially).
    clip: Option<Vec<u8>>,
}

impl Stroke {
    pub fn new(mask: &Mask, target: u8, brush: Brush) -> Self {
        Self {
            before: mask.clone(),
            cov: vec![0.0; mask.data.len()],
            target,
            brush,
            last: None,
            clip: None,
        }
    }

    /// Limit the stroke to the selection (a document-size mask).
    pub fn with_clip(mut self, clip: Option<Mask>) -> Self {
        self.clip = clip
            .filter(|c| c.data.len() == self.cov.len())
            .map(|c| (*c.data).clone());
        self
    }

    fn dab(&mut self, mask: &mut Mask, c: [f32; 2]) {
        let r = self.brush.radius.max(0.5);
        let (w, h) = (mask.width as i32, mask.height as i32);
        let x0 = ((c[0] - r).floor() as i32).max(0);
        let x1 = ((c[0] + r).ceil() as i32).min(w - 1);
        let y0 = ((c[1] - r).floor() as i32).max(0);
        let y1 = ((c[1] + r).ceil() as i32).min(h - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f32 + 0.5 - c[0];
                let dy = y as f32 + 0.5 - c[1];
                let mut f = falloff((dx * dx + dy * dy).sqrt() / r, self.brush.hardness);
                let i = (y * w + x) as usize;
                if let Some(c) = &self.clip {
                    f *= c[i] as f32 / 255.0;
                }
                if f > self.cov[i] {
                    self.cov[i] = f;
                    let b = self.before.data[i] as f32;
                    let v = b + (self.target as f32 - b) * f * self.brush.flow;
                    mask.data[i] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// Continue the stroke to point `p` (dabs with a step of ¼ radius).
    pub fn to(&mut self, mask: &mut Mask, p: [f32; 2]) {
        match self.last {
            None => self.dab(mask, p),
            Some(a) => {
                let d = ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt();
                let step = (self.brush.radius / 4.0).max(0.5);
                let n = (d / step).ceil().max(1.0) as usize;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    self.dab(mask, [a[0] + (p[0] - a[0]) * t, a[1] + (p[1] - a[1]) * t]);
                }
            }
        }
        self.last = Some(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_dab_paints_disc() {
        let mut m = Mask::filled(40, 40, 0);
        let b = Brush {
            radius: 10.0,
            hardness: 1.0,
            flow: 1.0,
        };
        let mut s = Stroke::new(&m, 255, b);
        s.to(&mut m, [20.0, 20.0]);
        assert_eq!(m.get(20, 20), 255);
        assert_eq!(m.get(20, 31), 0);
        let painted = m.data.iter().filter(|&&v| v == 255).count() as f32;
        assert!((painted - std::f32::consts::PI * 100.0).abs() < 25.0);
    }

    #[test]
    fn stroke_covers_line_without_accumulating_flow() {
        let mut m = Mask::filled(100, 20, 255);
        let b = Brush {
            radius: 4.0,
            hardness: 1.0,
            flow: 0.5,
        };
        let mut s = Stroke::new(&m, 0, b);
        s.to(&mut m, [5.0, 10.0]);
        s.to(&mut m, [95.0, 10.0]);
        s.to(&mut m, [5.0, 10.0]); // a repeated pass within the same stroke
        for x in 5..95 {
            assert_eq!(m.get(x, 10), 128, "x={x}");
        }
        assert_eq!(m.get(50, 2), 255);
        assert_eq!(s.before.get(50, 10), 255);
    }

    #[test]
    fn selection_clips_the_stroke() {
        let mut m = Mask::filled(40, 20, 0);
        let mut clip = Mask::filled(40, 20, 0);
        for y in 0..20 {
            for x in 0..20 {
                clip.set(x, y, 255);
            }
        }
        let b = Brush {
            radius: 30.0,
            hardness: 1.0,
            flow: 1.0,
        };
        let mut s = Stroke::new(&m, 255, b).with_clip(Some(clip));
        s.to(&mut m, [20.0, 10.0]);
        assert_eq!(
            (m.get(5, 10), m.get(19, 3), m.get(20, 10), m.get(35, 10)),
            (255, 255, 0, 0)
        );
    }

    #[test]
    fn soft_edge_falls_off() {
        assert_eq!(falloff(0.2, 0.5), 1.0);
        assert!(falloff(0.75, 0.5) > 0.0 && falloff(0.75, 0.5) < 1.0);
        assert_eq!(falloff(1.0, 0.5), 0.0);
    }
}
