//! Leafcia, the launcher's little leaf fox: how full and how happy she is, and
//! the berries (food points) earned by really playing.
//!
//! Points: the daemon counts the minutes a game runs *and* the pad was used
//! within the last minute (idle games and AFK don't count): one berry a
//! minute, at most DAILY_CAP a day. Fullness and joy go down slowly with
//! time (computed from the time passed, nothing runs in the background).
use crate::util::{now_epoch, paths, Kv};

pub const FEED_COST: i64 = 10;
pub const DAILY_CAP: i64 = 120;
const FULL_PER_HOUR: f64 = 3.5;
const JOY_PER_HOUR: f64 = 2.5;

#[derive(Clone, Debug)]
pub struct Pet {
    pub berries: i64,
    pub full: f64,
    pub joy: f64,
    pub fed: i64,
    pub born: i64,
    updated: i64,
    day: i64,
    today: i64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mood {
    Happy,
    Content,
    Hungry,
    Sad,
    Sleepy,
}

fn file() -> std::path::PathBuf {
    paths().sys.join("data/pet.txt")
}

/// Local hour (0-23) and day number.
fn local() -> (i32, i64) {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t = unsafe { libc::time(std::ptr::null_mut()) };
    unsafe { libc::localtime_r(&t, &mut tm) };
    (tm.tm_hour, (t as i64 + tm.tm_gmtoff as i64) / 86400)
}

impl Pet {
    pub fn load() -> Pet {
        let kv = Kv::load(&file());
        let now = now_epoch();
        let mut p = Pet {
            berries: kv.i("berries", 20),
            full: kv.s("full", "80").parse().unwrap_or(80.0),
            joy: kv.s("joy", "80").parse().unwrap_or(80.0),
            fed: kv.i("fed", 0),
            born: kv.i("born", now),
            updated: kv.i("updated", now),
            day: kv.i("day", 0),
            today: kv.i("today", 0),
        };
        p.catch_up(now);
        p
    }

    pub fn save(&self) {
        let mut kv = Kv::default();
        kv.set("berries", self.berries);
        kv.set("full", format!("{:.2}", self.full));
        kv.set("joy", format!("{:.2}", self.joy));
        kv.set("fed", self.fed);
        kv.set("born", self.born);
        kv.set("updated", self.updated);
        kv.set("day", self.day);
        kv.set("today", self.today);
        let _ = std::fs::create_dir_all(file().parent().unwrap());
        let _ = kv.save(&file());
    }

    /// Time passed since the last look: she got a bit hungrier (slower at night, asleep).
    fn catch_up(&mut self, now: i64) {
        let h = ((now - self.updated).max(0) as f64 / 3600.0).min(24.0 * 14.0);
        let night = if self.asleep() { 0.4 } else { 1.0 };
        self.full = (self.full - h * FULL_PER_HOUR * night).clamp(0.0, 100.0);
        // hungry makes her sadder faster
        let k = if self.full < 25.0 { 1.8 } else { 1.0 };
        self.joy = (self.joy - h * JOY_PER_HOUR * k * night).clamp(0.0, 100.0);
        self.updated = now;
    }

    pub fn asleep(&self) -> bool {
        let (h, _) = local();
        !(7..23).contains(&h)
    }

    pub fn mood(&self) -> Mood {
        if self.asleep() {
            Mood::Sleepy
        } else if self.full < 30.0 {
            Mood::Hungry
        } else if self.joy < 30.0 {
            Mood::Sad
        } else if self.joy > 75.0 && self.full > 60.0 {
            Mood::Happy
        } else {
            Mood::Content
        }
    }

    /// One berry for an active minute of play (daily cap). Returns whether it counted.
    pub fn earn(&mut self, n: i64) -> bool {
        let (_, day) = local();
        if day != self.day {
            self.day = day;
            self.today = 0;
        }
        let n = n.min(DAILY_CAP - self.today);
        if n <= 0 {
            return false;
        }
        self.today += n;
        self.berries += n;
        // she likes it when you play
        self.joy = (self.joy + 0.3 * n as f64).min(100.0);
        true
    }

    pub fn feed(&mut self) -> bool {
        self.catch_up(now_epoch());
        if self.berries < FEED_COST || self.full >= 98.0 {
            return false;
        }
        self.berries -= FEED_COST;
        self.full = (self.full + 25.0).min(100.0);
        self.joy = (self.joy + 4.0).min(100.0);
        self.fed += 1;
        true
    }

    pub fn pet(&mut self) {
        self.catch_up(now_epoch());
        self.joy = (self.joy + 6.0).min(100.0);
    }

    pub fn age_days(&self) -> i64 {
        (now_epoch() - self.born).max(0) / 86400
    }
}

/// Daemon side: one active minute of play passed.
pub fn earn_minute() {
    if !crate::theme::settings().pet {
        return;
    }
    let mut p = Pet::load();
    if p.earn(1) {
        p.save();
        // this game session's count, for the in-game menu
        let f = paths().tmp.join("pet_session");
        let n: i64 = crate::util::read_string(&f).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        crate::util::write_str(&f, &(n + 1).to_string());
    }
}

pub fn session_berries() -> i64 {
    crate::util::read_string(&paths().tmp.join("pet_session")).and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

pub fn session_reset() {
    let _ = std::fs::remove_file(paths().tmp.join("pet_session"));
}
