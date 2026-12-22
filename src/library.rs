//! Installed games (PortMaster ports) and their metadata.
//!
//! Startup reads a single index file (data/library.idx) instead of two small files
//! per game; it's rebuilt only when the ports/meta folders change (installer,
//! deletion) and updated in place when play statistics or favourites change.
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::util::{now_epoch, paths, read_string, Kv};

pub const ICON_BIG: i32 = 132;
pub const ICON_SMALL: i32 = 100;
pub const ICON_SHEET: i32 = 56;
const INDEX_VERSION: i64 = 3;

#[derive(Clone, Default, Debug)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub sh: String,  // file name inside ports dir
    pub dir: String, // game folder inside ports dir
    pub desc: String,
    pub genres: String,
    pub porter: String,
    pub runtime: Vec<String>,
    pub rtr: bool,
    pub runtime_ok: bool,
    pub added: i64,
    pub last: i64,
    pub plays: i64,
    pub playtime: i64,
    pub fav: bool,
    pub cpu: String,
    pub data_added: bool,
    pub has_art: bool,
    pub has_icon: bool,
}

impl Game {
    pub fn sh_path(&self) -> PathBuf {
        paths().ports.join(&self.sh)
    }
    pub fn meta_dir(&self) -> PathBuf {
        paths().meta.join(&self.id)
    }
    pub fn needs_files(&self) -> bool {
        !self.rtr && !self.data_added
    }
    /// Prerendered icon (smooth corners baked in) at one of the fixed sizes.
    pub fn icon_path(&self, size: i32) -> Option<PathBuf> {
        self.has_icon.then(|| self.meta_dir().join(format!("icon_{size}.qoi")))
    }
    pub fn bg_path(&self, blur: bool) -> Option<PathBuf> {
        self.has_art.then(|| self.meta_dir().join(if blur { "bgblur.qoi" } else { "bg.qoi" }))
    }
    pub fn save_state(&self) {
        let mut kv = Kv::default();
        kv.set("last", self.last);
        kv.set("plays", self.plays);
        kv.set("playtime", self.playtime);
        kv.set("fav", self.fav as i32);
        kv.set("cpu", &self.cpu);
        kv.set("data_added", self.data_added as i32);
        let _ = kv.save(&self.meta_dir().join("state.txt"));
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id, "title": self.title, "sh": self.sh, "dir": self.dir,
            "desc": self.desc, "genres": self.genres, "porter": self.porter,
            "runtime": self.runtime, "rtr": self.rtr, "added": self.added,
            "last": self.last, "plays": self.plays, "playtime": self.playtime,
            "fav": self.fav, "cpu": self.cpu, "data_added": self.data_added,
            "art": self.has_art, "icon": self.has_icon,
        })
    }
    fn from_json(v: &Value) -> Option<Game> {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let i = |k: &str| v[k].as_i64().unwrap_or(0);
        let b = |k: &str| v[k].as_bool().unwrap_or(false);
        let runtime: Vec<String> = v["runtime"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        Some(Game {
            id: v["id"].as_str()?.to_string(),
            title: s("title"),
            sh: s("sh"),
            dir: s("dir"),
            desc: s("desc"),
            genres: s("genres"),
            porter: s("porter"),
            runtime_ok: runtime.iter().all(|r| runtime_present(r)),
            runtime,
            rtr: v["rtr"].as_bool().unwrap_or(true),
            added: i("added"),
            last: i("last"),
            plays: i("plays"),
            playtime: i("playtime"),
            fav: b("fav"),
            cpu: s("cpu"),
            data_added: b("data_added"),
            has_art: b("art"),
            has_icon: b("icon"),
        })
    }
}

pub fn runtime_present(r: &str) -> bool {
    let p = paths();
    let base = r.trim_end_matches(".squashfs");
    p.pmlibs.join(format!("{base}.squashfs")).exists() || p.pmlibs.join(r).exists() || p.pmrt.join(base).exists()
}

pub fn load_game(id: &str) -> Option<Game> {
    let dir = paths().meta.join(id);
    let info = Kv::load(&dir.join("info.txt"));
    if info.0.is_empty() {
        return None;
    }
    let st = Kv::load(&dir.join("state.txt"));
    let sh = info.s("sh", "");
    if sh.is_empty() || !paths().ports.join(&sh).exists() {
        return None;
    }
    let runtime: Vec<String> = info.s("runtime", "").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let runtime_ok = runtime.iter().all(|r| runtime_present(r));
    Some(Game {
        id: id.to_string(),
        title: info.s("title", id),
        sh,
        dir: info.s("dir", ""),
        desc: info.s("desc", ""),
        genres: info.s("genres", ""),
        porter: info.s("porter", ""),
        runtime,
        rtr: info.i("rtr", 1) != 0,
        runtime_ok,
        added: info.i("added", 0),
        last: st.i("last", 0),
        plays: st.i("plays", 0),
        playtime: st.i("playtime", 0),
        fav: st.i("fav", 0) != 0,
        cpu: st.s("cpu", ""),
        data_added: st.i("data_added", 0) != 0,
        has_art: dir.join("bg.qoi").exists() && dir.join("bgblur.qoi").exists(),
        has_icon: dir.join(format!("icon_{ICON_BIG}.qoi")).exists(),
    })
}

fn mtime(p: &Path) -> i64 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(p).map(|m| m.mtime() * 1000 + m.mtime_nsec() / 1_000_000).unwrap_or(0)
}

fn stamp() -> String {
    let p = paths();
    format!("{}:{}:{}", INDEX_VERSION, mtime(&p.ports), mtime(&p.meta))
}

fn index_path() -> PathBuf {
    paths().sys.join("data/library.idx")
}

pub fn invalidate_index() {
    let _ = fs::remove_file(index_path());
}

pub fn save_index(games: &[Game]) {
    let v = json!({ "stamp": stamp(), "games": games.iter().map(|g| g.to_json()).collect::<Vec<_>>() });
    let _ = crate::util::write_atomic(&index_path(), v.to_string().as_bytes());
}

fn read_index() -> Option<Vec<Game>> {
    let s = read_string(&index_path())?;
    let v: Value = serde_json::from_str(&s).ok()?;
    if v["stamp"].as_str()? != stamp() {
        return None;
    }
    v["games"].as_array().map(|a| a.iter().filter_map(Game::from_json).collect())
}

/// Full scan: metadata for loose scripts, then every meta dir.
fn scan() -> Vec<Game> {
    let p = paths();
    let known: std::collections::HashSet<String> = fs::read_dir(&p.meta)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| read_string(&e.path().join("info.txt")).and_then(|s| s.lines().find_map(|l| l.strip_prefix("sh=").map(|v| v.trim().to_lowercase()))))
                .collect()
        })
        .unwrap_or_default();
    if let Ok(rd) = fs::read_dir(&p.ports) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.to_lowercase().ends_with(".sh") && !known.contains(&name.to_lowercase()) {
                let _ = crate::installer::make_meta(&e.path());
            }
        }
    }
    fs::read_dir(&p.meta).map(|rd| rd.flatten().filter_map(|e| load_game(&e.file_name().to_string_lossy())).collect()).unwrap_or_default()
}

/// Load all games (index fast path, full scan as fallback).
pub fn load() -> Vec<Game> {
    let p = paths();
    let _ = fs::create_dir_all(&p.meta);
    let _ = fs::create_dir_all(&p.ports);
    let t = crate::util::now_ms();
    let (mut games, from_index) = match read_index() {
        Some(g) => (g, true),
        None => (scan(), false),
    };
    let changed = record_last_run(&mut games);
    if crate::installer::custom_icons(&games) {
        for g in games.iter_mut() {
            g.has_icon = g.meta_dir().join(format!("icon_{ICON_BIG}.qoi")).exists();
        }
    }
    if !from_index || changed {
        save_index(&games);
    }
    crate::logln!("library: {} games in {} ms ({})", games.len(), crate::util::now_ms() - t, if from_index { "index" } else { "scan" });
    games
}

/// Boot loop writes "/tmp/leafyui/last_run" = "id start end" after a game exits.
fn record_last_run(games: &mut [Game]) -> bool {
    let f = paths().tmp.join("last_run");
    let mut changed = false;
    if let Some(s) = read_string(&f) {
        let parts: Vec<&str> = s.split_whitespace().collect();
        if parts.len() >= 3 {
            let (start, end) = (parts[1].parse::<i64>().unwrap_or(0), parts[2].parse::<i64>().unwrap_or(0));
            if let Some(g) = games.iter_mut().find(|g| g.id == parts[0]) {
                g.last = if end > 1_600_000_000 { end } else { now_epoch() };
                g.plays += 1;
                if end > start && end - start < 86400 {
                    g.playtime += end - start;
                }
                g.save_state();
                changed = true;
            }
        }
        let _ = fs::remove_file(f);
    }
    changed
}

/// Favourites first (when chosen), then by the chosen order.
pub fn sort(games: &mut [Game], order: &str, fav_first: bool) {
    let title = |g: &Game| g.title.to_lowercase();
    games.sort_by(|a, b| {
        let fav = if fav_first { b.fav.cmp(&a.fav) } else { std::cmp::Ordering::Equal };
        fav.then_with(|| match order {
            "alpha" => title(a).cmp(&title(b)),
            "plays" => b.plays.cmp(&a.plays).then_with(|| title(a).cmp(&title(b))),
            "playtime" => b.playtime.cmp(&a.playtime).then_with(|| title(a).cmp(&title(b))),
            "added" => b.added.cmp(&a.added).then_with(|| title(a).cmp(&title(b))),
            _ => b.last.max(b.added).cmp(&a.last.max(a.added)).then_with(|| title(a).cmp(&title(b))),
        })
    });
}

pub fn delete(g: &Game) -> std::io::Result<()> {
    let p = paths();
    let _ = fs::remove_file(p.ports.join(&g.sh));
    if !g.dir.is_empty() && !g.dir.contains("..") && !g.dir.contains('/') {
        let d = p.ports.join(&g.dir);
        if d.is_dir() {
            fs::remove_dir_all(d)?;
        }
    }
    invalidate_index();
    fs::remove_dir_all(g.meta_dir())
}

