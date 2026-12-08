//! Відтворення анімації фото: поточний кадр і годинник.
use gc_core::Animation;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct AnimPlayer {
    /// Показаний кадр циклу.
    pub frame: u32,
    /// Початок відліку: (момент, кадр на цей момент).
    clock: Option<(Instant, u32)>,
    /// Документ уже ставав анімованим: панель «Таймлайн» показано й відтворення запущено.
    pub introduced: bool,
}

impl AnimPlayer {
    pub fn playing(&self) -> bool {
        self.clock.is_some()
    }

    pub fn play(&mut self) {
        if self.clock.is_none() {
            self.clock = Some((Instant::now(), self.frame));
        }
    }

    pub fn pause(&mut self) {
        self.clock = None;
    }

    pub fn toggle(&mut self) {
        if self.playing() {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Перейти на кадр (відтворення продовжується з нього).
    pub fn seek(&mut self, a: &Animation, k: u32) {
        self.frame = k % a.frames();
        if self.clock.is_some() {
            self.clock = Some((Instant::now(), self.frame));
        }
    }

    pub fn step(&mut self, a: &Animation, d: i64) {
        let n = a.frames() as i64;
        self.seek(a, (self.frame as i64 + d).rem_euclid(n) as u32);
    }

    /// Кадр, який має бути зараз за годинником (без відтворення — поточний).
    pub fn due(&self, a: &Animation) -> u32 {
        match self.clock {
            Some((t, k0)) => {
                let k = (t.elapsed().as_secs_f64() * a.fps() as f64) as u64 + k0 as u64;
                (k % a.frames() as u64) as u32
            }
            None => self.frame,
        }
    }

    /// Час до наступного кадру.
    pub fn frame_interval(a: &Animation) -> Duration {
        Duration::from_secs_f64(1.0 / a.fps() as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_step_and_wrap() {
        let a = Animation {
            duration: 1.0,
            fps: 10,
        };
        let mut p = AnimPlayer::default();
        p.step(&a, -1);
        assert_eq!(p.frame, 9);
        p.seek(&a, 23);
        assert_eq!(p.frame, 3);
        assert_eq!(p.due(&a), 3);
        p.play();
        assert!(p.playing());
        assert!(p.due(&a) < 10);
        p.toggle();
        assert!(!p.playing());
    }
}
