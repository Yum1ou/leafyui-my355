//! Animations: M3 Expressive springs, classic quad easing, or off.
use crate::theme::AnimMode;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};

static MODE: AtomicU8 = AtomicU8::new(1);
static SPEED: AtomicU32 = AtomicU32::new(100);
pub fn set_mode(m: AnimMode) {
    MODE.store(m as u8, Ordering::Relaxed);
}
pub fn mode() -> AnimMode {
    match MODE.load(Ordering::Relaxed) {
        0 => AnimMode::Off,
        2 => AnimMode::Quad,
        3 => AnimMode::Linear,
        _ => AnimMode::Spring,
    }
}
/// Animation speed in percent (100 = M3 timings, 200 = twice as fast).
pub fn set_speed(pct: i32) {
    SPEED.store(pct.clamp(25, 400) as u32, Ordering::Relaxed);
}
pub fn speed() -> f32 {
    SPEED.load(Ordering::Relaxed) as f32 / 100.0
}

#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub stiffness: f32,
    pub damping: f32, // ratio
    pub dur: f32,     // seconds, for quad
}
// Compose M3 Expressive motion scheme
pub const SPATIAL: Spec = Spec { stiffness: 380.0, damping: 0.8, dur: 0.24 };
/// opening a game: a touch slower, slight overshoot (Android's app launch)
pub const LAUNCH: Spec = Spec { stiffness: 200.0, damping: 0.82, dur: 0.42 };
pub const SPATIAL_FAST: Spec = Spec { stiffness: 800.0, damping: 0.6, dur: 0.16 };
pub const SPATIAL_SLOW: Spec = Spec { stiffness: 200.0, damping: 0.8, dur: 0.36 };
pub const EFFECTS: Spec = Spec { stiffness: 1600.0, damping: 1.0, dur: 0.15 };
pub const EFFECTS_SLOW: Spec = Spec { stiffness: 800.0, damping: 1.0, dur: 0.25 };

#[derive(Clone, Copy, Debug)]
pub struct Anim {
    pub v: f32,
    target: f32,
    vel: f32,
    from: f32,
    t: f32,
    spec: Spec,
    eps: f32,
    active: bool,
}

impl Anim {
    pub fn new(v: f32, spec: Spec, eps: f32) -> Anim {
        Anim { v, target: v, vel: 0.0, from: v, t: 0.0, spec, eps, active: false }
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn to(&mut self, target: f32) {
        if (target - self.target).abs() < f32::EPSILON && !self.active && (self.v - target).abs() < self.eps {
            return;
        }
        self.target = target;
        match mode() {
            AnimMode::Off => {
                self.v = target;
                self.vel = 0.0;
                self.active = false;
            }
            AnimMode::Quad | AnimMode::Linear => {
                self.from = self.v;
                self.t = 0.0;
                self.active = (self.v - target).abs() > self.eps;
            }
            AnimMode::Spring => {
                self.active = (self.v - target).abs() > self.eps || self.vel.abs() > self.eps;
            }
        }
    }
    pub fn snap(&mut self, v: f32) {
        self.v = v;
        self.target = v;
        self.vel = 0.0;
        self.active = false;
    }
    pub fn active(&self) -> bool {
        self.active
    }
    /// Current velocity in units per second (for motion blur).
    pub fn velocity(&self) -> f32 {
        match mode() {
            AnimMode::Spring => self.vel,
            AnimMode::Quad | AnimMode::Linear if self.active => {
                let d = self.spec.dur / speed();
                let k = if mode() == AnimMode::Quad { 2.0 * (1.0 - self.t) } else { 1.0 };
                (self.target - self.from) * k / d
            }
            _ => 0.0,
        }
    }
    /// Advance by dt seconds; returns true while still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.active {
            return false;
        }
        let dt = dt * speed();
        match mode() {
            AnimMode::Off => {
                self.snap(self.target);
            }
            AnimMode::Quad | AnimMode::Linear => {
                self.t += dt / self.spec.dur;
                if self.t >= 1.0 {
                    self.snap(self.target);
                } else {
                    let p = if mode() == AnimMode::Quad { 1.0 - (1.0 - self.t) * (1.0 - self.t) } else { self.t };
                    self.v = self.from + (self.target - self.from) * p;
                }
            }
            AnimMode::Spring => {
                let k = self.spec.stiffness;
                let c = 2.0 * self.spec.damping * k.sqrt();
                let mut left = dt.min(0.1);
                while left > 0.0 {
                    let h = left.min(0.002);
                    let a = -k * (self.v - self.target) - c * self.vel;
                    self.vel += a * h;
                    self.v += self.vel * h;
                    left -= h;
                }
                if (self.v - self.target).abs() < self.eps && self.vel.abs() < self.eps * 4.0 {
                    self.snap(self.target);
                }
            }
        }
        self.active
    }
}
