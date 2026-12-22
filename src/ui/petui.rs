//! Leafcia's own screen: her, big, breathing and blinking; how full and how
//! happy she is; the berries earned by playing; feed (10 berries) and pet.
use super::*;
use crate::gfx::Shape;
use crate::pet::{Mood, Pet, FEED_COST};
use crate::petart::{self, Face as PFace};

pub struct PetUi {
    pub pet: Pet,
    /// 0 feed, 1 pet
    sel: usize,
    /// a reaction (since ms): happy face and a little hop, with a word
    react: Option<(u64, &'static str)>,
    t0: u64,
}

impl App {
    pub(super) fn open_pet(&mut self) {
        self.pet_ui = Some(PetUi { pet: Pet::load(), sel: 0, react: None, t0: now_ms() });
        self.push(Screen::Pet);
    }

    pub(super) fn key_pet(&mut self, k: Key) {
        let Some(p) = self.pet_ui.as_mut() else { return };
        match k {
            Key::B => {
                p.pet.save();
                self.pet_ui = None;
                self.pop();
                return;
            }
            Key::Left | Key::Right => {
                p.sel = if k == Key::Left { 0 } else { 1 };
                hw::play("nav");
            }
            Key::A => {
                if p.sel == 0 {
                    if p.pet.feed() {
                        p.react = Some((now_ms(), "pet.yum"));
                        hw::play("select");
                    } else if p.pet.berries < FEED_COST {
                        p.react = Some((now_ms(), "pet.no_berries"));
                        hw::play("error");
                    } else {
                        p.react = Some((now_ms(), "pet.full"));
                        hw::play("error");
                    }
                } else {
                    p.pet.pet();
                    p.react = Some((now_ms(), if p.pet.asleep() { "pet.sleepy" } else { "pet.purr" }));
                    hw::play("select");
                }
                p.pet.save();
            }
            _ => {}
        }
        self.dirty = true;
    }

    /// Her face for a mood (and a reaction going on).
    pub(super) fn pet_face(mood: Mood, reacting: bool) -> PFace {
        match (mood, reacting) {
            (_, true) => PFace::Happy,
            (Mood::Sleepy, _) => PFace::Asleep,
            (Mood::Hungry | Mood::Sad, _) => PFace::Sad,
            _ => PFace::Open,
        }
    }

    pub(super) fn draw_pet(&mut self, fb: &mut Surface) {
        self.page_bg(fb);
        let th = self.th.clone();
        self.draw_status(fb);
        let Some(p) = self.pet_ui.as_ref() else { return };
        let now = now_ms();
        let react = p.react.filter(|(t, _)| now - t < 1600);
        let mood = p.pet.mood();
        let face = Self::pet_face(mood, react.is_some_and(|(_, w)| w == "pet.yum" || w == "pet.purr"));
        // her spot: a soft round M3 shape behind her
        let (cx, cy) = (200.0, 236.0);
        fb.shape(cx, cy + 10.0, 150.0, Shape::Cookie9, 0.0, Shape::Cookie9, (now - p.t0) as f32 / 9000.0, alpha(th.primary_container, 150));
        let mut pose = petart::idle_pose(now - p.t0, face);
        // a little hop when she's happy
        let hop = react.map(|(t, _)| {
            let u = ((now - t) as f32 / 600.0).min(1.0);
            (u * std::f32::consts::PI * 2.0).sin().abs() * 18.0 * (1.0 - u)
        });
        if react.is_some() {
            pose.tail = ((now - p.t0) as f32 / 90.0).sin() * 0.3;
        }
        petart::draw(fb, cx, cy - hop.unwrap_or(0.0), 250.0, &pose, &th);
        if face == PFace::Asleep {
            // z z
            let t = ((now - p.t0) % 2400) as f32 / 2400.0;
            for i in 0..2 {
                let u = (t + i as f32 * 0.5) % 1.0;
                let a = ((1.0 - u) * 255.0) as i32;
                text::draw_base(fb, Face::Title, 18 + i * 6, (cx + 70.0 + u * 30.0) as i32, (cy - 110.0 - u * 50.0) as i32, "z", alpha(th.on_surface_variant, a), 0);
            }
        }
        // a word from her
        if let Some((_, w)) = react {
            let s = t!(w);
            let tw = text::measure(Face::Title, 16, s);
            let b = rect(cx as i32 + 40, 74, tw + 28, 38);
            w::panel(fb, b, 19.0, th.tertiary_container);
            text::draw_base(fb, Face::Title, 16, b.x + 14, b.y + 25, s, th.on_tertiary_container, 0);
        }
        // the right side: name, mood, bars, berries
        let x = 350;
        let wdt = W - x - 24;
        text::draw_base(fb, Face::Display, 36, x, 112, t!("pet.name"), th.on_surface, wdt);
        let mood_s = t!(match mood {
            Mood::Happy => "pet.mood.happy",
            Mood::Content => "pet.mood.content",
            Mood::Hungry => "pet.mood.hungry",
            Mood::Sad => "pet.mood.sad",
            Mood::Sleepy => "pet.mood.sleepy",
        });
        w::chip(fb, x, 126, ic::PETS, mood_s, th.secondary_container, th.on_secondary_container);
        let bar = |fb: &mut Surface, y: i32, label: &str, v: f64, c: u32| {
            text::draw_base(fb, Face::Label, 14, x, y, label, th.on_surface_variant, wdt);
            let r = rect(x, y + 10, wdt, 12);
            // M3 progress: active part, a gap, the track, the stop dot
            let act = ((r.w as f64 * v / 100.0) as i32).clamp(0, r.w);
            if act > 0 {
                fb.rrect1(rect(r.x, r.y, act, r.h), 6.0, c);
            }
            if act + 8 < r.w {
                fb.rrect1(rect(r.x + act + 6, r.y, r.w - act - 6, r.h), 6.0, alpha(th.secondary_container, 255));
                fb.rrect1(rect(r.x + r.w - 9, r.cy() - 2, 4, 4), 2.0, c);
            }
        };
        bar(fb, 196, t!("pet.full_bar"), p.pet.full, th.primary);
        bar(fb, 244, t!("pet.joy_bar"), p.pet.joy, th.tertiary);
        // berries
        let br = rect(x, 278, wdt, 52);
        w::panel(fb, br, 18.0, alpha(th.sc_high, 220));
        fb.shape((br.x + 28) as f32, br.cy() as f32, 16.0, Shape::Cookie9, 0.0, Shape::Cookie9, 0.0, th.tertiary);
        text::draw_base(fb, Face::Headline, 22, br.x + 54, br.y + 33, &p.pet.berries.to_string(), th.on_surface, 0);
        let nw = text::measure(Face::Headline, 22, &p.pet.berries.to_string());
        text::draw_base(fb, Face::Body, 13, br.x + 62 + nw, br.y + 32, &format!("{} · {}", t!("pet.berries"), t!("pet.meal", FEED_COST)), th.on_surface_variant, br.w - 70 - nw);
        // buttons
        let labels = [(ic::COOKIE, t!("pet.feed").to_string()), (ic::PETS, t!("pet.pet").to_string())];
        let bw = (wdt - 10) / 2;
        for (i, (icon, l)) in labels.iter().enumerate() {
            let r = rect(x + i as i32 * (bw + 10), 346, bw, 52);
            let on = p.sel == i;
            let (bg, fg) = if on { (th.primary, th.on_primary) } else { (th.primary_container, th.on_primary_container) };
            if on {
                fb.ring(r.inset(-4), 30.0, 3.0, th.on_surface);
            }
            w::button(fb, r, l, Some(*icon), bg, fg, 0.0, false, &th);
        }
        let earned = format!("{} · {}", t!("pet.how"), t!("pet.days", p.pet.age_days() + 1));
        text::draw_base(fb, Face::Body, 13, 24, 420, &earned, th.on_surface_variant, W - 48);
        w::hint(fb, 28, 450, "B", t!("common.back"), &th);
    }

    pub(super) fn pet_animating(&self) -> bool {
        self.screen() == Screen::Pet
    }
}
