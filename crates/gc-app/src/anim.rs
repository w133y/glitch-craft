//! Photo animation playback: the current frame and the clock.
use gc_core::Animation;
use std::time::{Duration, Instant};

pub struct AnimPlayer {
    /// The shown frame of the cycle.
    pub frame: u32,
    /// The reference point: (instant, frame at that instant).
    clock: Option<(Instant, u32)>,
    /// The document has already become animated: the "Timeline" panel is shown and playback started.
    pub introduced: bool,
    /// Preview only (the exported file is not affected): playback speed, 0.25…2.
    pub speed: f32,
    /// Preview: forwards, then backwards.
    pub pingpong: bool,
    /// Preview: loop only these frames (first, last), both included.
    pub range: Option<(u32, u32)>,
}

impl Default for AnimPlayer {
    fn default() -> Self {
        Self {
            frame: 0,
            clock: None,
            introduced: false,
            speed: 1.0,
            pingpong: false,
            range: None,
        }
    }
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

    /// Go to a frame (playback continues from it).
    pub fn seek(&mut self, a: &Animation, k: u32) {
        self.frame = k % a.frames();
        if self.clock.is_some() {
            self.clock = Some((Instant::now(), self.frame));
        }
    }

    /// The looped frames (first, last) of the preview.
    pub fn bounds(&self, a: &Animation) -> (u32, u32) {
        let last = a.frames() - 1;
        match self.range {
            Some((lo, hi)) if lo.min(last) < hi.min(last) => (lo.min(last), hi.min(last)),
            _ => (0, last),
        }
    }

    /// Set (or move) the start or the end of the preview loop at `k`.
    pub fn set_range(&mut self, a: &Animation, k: u32, end: bool) {
        let (lo, hi) = self.bounds(a);
        let r = if end { (lo, k) } else { (k, hi) };
        self.range = (r.0 < r.1).then_some(r);
        self.restart();
    }

    fn restart(&mut self) {
        if self.clock.is_some() {
            self.clock = Some((Instant::now(), self.frame));
        }
    }

    /// Change the preview speed (keeps the shown frame).
    pub fn set_speed(&mut self, s: f32) {
        self.speed = s.clamp(0.1, 4.0);
        self.restart();
    }

    pub fn step(&mut self, a: &Animation, d: i64) {
        let n = a.frames() as i64;
        self.seek(a, (self.frame as i64 + d).rem_euclid(n) as u32);
    }

    /// The frame that should be shown now by the clock (without playback — the current one).
    pub fn due(&self, a: &Animation) -> u32 {
        match self.clock {
            Some((t, k0)) => {
                let ticks = (t.elapsed().as_secs_f64() * a.fps() as f64 * self.speed as f64) as u64;
                self.after(a, k0, ticks)
            }
            None => self.frame,
        }
    }

    /// The frame `ticks` frames of playback after frame `k0`, within the loop.
    pub fn after(&self, a: &Animation, k0: u32, ticks: u64) -> u32 {
        let (lo, hi) = self.bounds(a);
        let n = (hi - lo + 1) as u64;
        let start = (k0.clamp(lo, hi) - lo) as u64;
        if self.pingpong && n > 1 {
            let cycle = 2 * n - 2;
            let p = (start + ticks) % cycle;
            lo + (if p < n { p } else { cycle - p }) as u32
        } else {
            lo + ((start + ticks) % n) as u32
        }
    }

    /// Time until the next frame.
    pub fn frame_interval(&self, a: &Animation) -> Duration {
        Duration::from_secs_f64(1.0 / (a.fps() as f64 * self.speed.max(0.1) as f64))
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

    #[test]
    fn preview_speed_ping_pong_and_part_of_the_loop() {
        let a = Animation {
            duration: 1.0,
            fps: 10,
        };
        let mut p = AnimPlayer::default();
        let run = |p: &AnimPlayer, k0, n| (0..n).map(|t| p.after(&a, k0, t)).collect::<Vec<_>>();
        assert_eq!(run(&p, 8, 4), [8, 9, 0, 1]);
        p.pingpong = true;
        assert_eq!(run(&p, 7, 6), [7, 8, 9, 8, 7, 6]);
        p.set_range(&a, 2, false);
        p.set_range(&a, 4, true);
        assert_eq!(p.bounds(&a), (2, 4));
        assert_eq!(run(&p, 0, 6), [2, 3, 4, 3, 2, 3], "starts inside the loop");
        p.pingpong = false;
        assert_eq!(run(&p, 3, 4), [3, 4, 2, 3]);
        // An end before the start clears the part; so does a range past the end.
        p.set_range(&a, 1, true);
        assert_eq!(p.bounds(&a), (0, 9));
        p.range = Some((5, 40));
        assert_eq!(p.bounds(&a), (5, 9));
        p.set_speed(2.0);
        assert_eq!(p.frame_interval(&a), Duration::from_millis(50));
    }
}
