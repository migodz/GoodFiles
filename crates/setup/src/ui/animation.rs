//! Values that move over time. See docs/design/motion.md.

use super::theme::motion::EASE_OUT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ease {
    Out,
    Linear,
}

/// `ease-in-out` of CSS, for the bar whose progress is not known.
pub fn in_out(part: f64) -> f64 {
    curve([0.42, 0.0, 0.58, 1.0], part)
}

/// A value on its way to another one. Times are in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moving {
    from: f32,
    to: f32,
    start: f64,
    duration: f64,
    ease: Ease,
}

impl Moving {
    pub fn at_rest(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            start: 0.0,
            duration: 0.0,
            ease: Ease::Linear,
        }
    }

    pub fn between(from: f32, to: f32, now: f64, duration: f64, ease: Ease) -> Self {
        Self {
            from,
            to,
            start: now,
            duration,
            ease,
        }
    }

    /// Goes on from where the value is now, so that a change of direction never jumps.
    pub fn to(self, to: f32, now: f64, duration: f64, ease: Ease) -> Self {
        if self.to == to {
            return self;
        }
        Self::between(self.at(now), to, now, duration, ease)
    }

    pub fn at(&self, now: f64) -> f32 {
        if !self.moves(now) {
            return self.to;
        }
        if now <= self.start {
            return self.from;
        }
        let part = (now - self.start) / self.duration;
        let part = match self.ease {
            Ease::Linear => part,
            Ease::Out => curve(EASE_OUT, part),
        };
        self.from + (self.to - self.from) * part as f32
    }

    pub fn end(&self) -> f32 {
        self.to
    }

    pub fn moves(&self, now: f64) -> bool {
        now < self.start + self.duration
    }
}

/// `cubic-bezier()` of CSS at `x`.
fn curve([x1, y1, x2, y2]: [f64; 4], x: f64) -> f64 {
    let bezier = |a: f64, b: f64, t: f64| {
        let rest = 1.0 - t;
        3.0 * a * rest * rest * t + 3.0 * b * rest * t * t + t * t * t
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let middle = (low + high) / 2.0;
        if bezier(x1, x2, middle) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    bezier(y1, y2, (low + high) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_arrive_and_turn_around_without_a_jump() {
        let forth = Moving::between(0.0, 10.0, 100.0, 200.0, Ease::Out);
        assert_eq!(forth.at(100.0), 0.0);
        let half = forth.at(200.0);
        assert!(half > 8.0 && half < 10.0);
        assert!(!forth.moves(300.0));
        assert_eq!(forth.at(300.0), 10.0);
        let back = forth.to(0.0, 200.0, 200.0, Ease::Linear);
        assert_eq!(back.at(200.0), half);
        assert_eq!(back.at(400.0), 0.0);
        // Asking for the same end again does not start over.
        assert_eq!(back.to(0.0, 250.0, 200.0, Ease::Linear), back);
    }
}
