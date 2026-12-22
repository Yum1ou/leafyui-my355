//! Music: the library (Music folder, tags, covers), lyrics (LRC with word
//! timing), smart shuffle and the player thread (decode -> DSP -> ALSA, gapless).
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTag, StandardVisualKey};
use symphonia::core::units::{Time, TimeBase, Timestamp};

use crate::audio::{self, Card, Dsp, DspCfg, Fmt, Pcm};
use crate::folders::{self, Folder};
use crate::gfx::Surface;
use crate::util::{now_epoch, paths, read_string, write_str};

pub fn data_dir() -> PathBuf {
    paths().sys.join("data").join("music")
}

const EXTS: [&str; 8] = ["flac", "mp3", "ogg", "oga", "wav", "wave", "m4a", "alac"];

// ------------------------------------------------------------------ library
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub rel: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub no: u32,
    pub disc: u32,
    pub dur: f32,
    pub rate: u32,
    pub bits: u32,
    pub codec: String,
    pub art: bool,
    stamp: String,
}

impl Track {
    pub fn path(&self) -> PathBuf {
        folders::path(Folder::Music).join(&self.rel)
    }
}

pub struct Album {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub dir: PathBuf,
    pub tracks: Vec<usize>,
}

#[derive(Default)]
pub struct Library {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<(String, Vec<usize>)>,
    /// track -> album
    pub album_of: Vec<usize>,
    pub by_rel: HashMap<String, usize>,
    /// all tracks by title
    pub songs: Vec<usize>,
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().map(|x| x.to_string_lossy().to_lowercase()).is_some_and(|x| EXTS.contains(&x.as_str())) {
            out.push(p);
        }
    }
}

fn stamp(p: &Path) -> String {
    let m = std::fs::metadata(p).ok();
    let size = m.as_ref().map(|m| m.len()).unwrap_or(0);
    let mt = m.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    format!("{size}:{mt}")
}

fn probe(p: &Path) -> Option<Box<dyn FormatReader>> {
    let f = std::fs::File::open(p).ok()?;
    let mss = MediaSourceStream::new(Box::new(f), Default::default());
    let mut hint = Hint::new();
    if let Some(e) = p.extension() {
        hint.with_extension(&e.to_string_lossy());
    }
    symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).ok()
}

fn secs(tb: Option<TimeBase>, ts: u64, rate: u32) -> f64 {
    match tb.and_then(|tb| tb.calc_time(Timestamp::new(ts as i64))) {
        Some(t) => t.as_nanos() as f64 / 1e9,
        None if rate > 0 => ts as f64 / rate as f64,
        None => 0.0,
    }
}

fn read_track(p: &Path, rel: String) -> Track {
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let codec = p.extension().unwrap_or_default().to_string_lossy().to_uppercase().replace("OGA", "OGG").replace("WAVE", "WAV");
    let mut t = Track { rel, title: stem, codec, stamp: stamp(p), ..Default::default() };
    let Some(mut fmt) = probe(p) else { return t };
    if let Some(tr) = fmt.default_track(TrackType::Audio) {
        if let Some(a) = tr.codec_params.as_ref().and_then(|c| c.audio()) {
            t.rate = a.sample_rate.unwrap_or(0);
            t.bits = a.bits_per_sample.unwrap_or(0);
        }
        if let Some(n) = tr.num_frames {
            t.dur = secs(tr.time_base, n, t.rate) as f32;
        }
    }
    let mut md = fmt.metadata();
    let rev = md.skip_to_latest().cloned().or_else(|| md.current().cloned());
    if let Some(rev) = rev {
        for tag in rev.media.tags.iter().chain(rev.per_track.iter().flat_map(|p| p.metadata.tags.iter())) {
            match &tag.std {
                Some(StandardTag::TrackTitle(s)) if !s.trim().is_empty() => t.title = s.trim().to_string(),
                Some(StandardTag::Artist(s)) if t.artist.is_empty() => t.artist = s.trim().to_string(),
                Some(StandardTag::Album(s)) => t.album = s.trim().to_string(),
                Some(StandardTag::AlbumArtist(s)) => t.album_artist = s.trim().to_string(),
                Some(StandardTag::TrackNumber(n)) => t.no = *n as u32,
                Some(StandardTag::DiscNumber(n)) => t.disc = *n as u32,
                _ => {}
            }
        }
        t.art = !rev.media.visuals.is_empty();
    }
    t
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

fn load_index() -> HashMap<String, Track> {
    let mut m = HashMap::new();
    let Some(s) = read_string(&data_dir().join("index.tsv")) else { return m };
    for line in s.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 13 {
            continue;
        }
        let t = Track {
            rel: f[0].into(),
            stamp: f[1].into(),
            title: f[2].into(),
            artist: f[3].into(),
            album: f[4].into(),
            album_artist: f[5].into(),
            no: f[6].parse().unwrap_or(0),
            disc: f[7].parse().unwrap_or(0),
            dur: f[8].parse().unwrap_or(0.0),
            rate: f[9].parse().unwrap_or(0),
            bits: f[10].parse().unwrap_or(0),
            codec: f[11].into(),
            art: f[12] == "1",
        };
        m.insert(t.rel.clone(), t);
    }
    m
}

fn save_index(tracks: &[Track]) {
    let mut s = String::new();
    for t in tracks {
        s.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.2}\t{}\t{}\t{}\t{}\n",
            clean(&t.rel),
            t.stamp,
            clean(&t.title),
            clean(&t.artist),
            clean(&t.album),
            clean(&t.album_artist),
            t.no,
            t.disc,
            t.dur,
            t.rate,
            t.bits,
            t.codec,
            t.art as u8
        ));
    }
    let _ = std::fs::create_dir_all(data_dir());
    write_str(&data_dir().join("index.tsv"), &s);
}

fn fold(s: &str) -> String {
    s.to_lowercase()
}

impl Library {
    fn build(mut tracks: Vec<Track>) -> Library {
        tracks.sort_by(|a, b| a.rel.cmp(&b.rel));
        let mut lib = Library { album_of: vec![0; tracks.len()], ..Default::default() };
        // albums: by tag (album artist or artist + album), else by folder
        let mut idx: HashMap<String, usize> = HashMap::new();
        for (i, t) in tracks.iter().enumerate() {
            let dir = Path::new(&t.rel).parent().map(|p| p.to_path_buf()).unwrap_or_default();
            let key = if t.album.is_empty() {
                format!("dir:{}", dir.display())
            } else {
                format!("{}\u{1}{}", fold(if t.album_artist.is_empty() { &t.artist } else { &t.album_artist }), fold(&t.album))
            };
            let n = *idx.entry(key.clone()).or_insert_with(|| {
                let title = if t.album.is_empty() { dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| t!("music.unknown_album").into()) } else { t.album.clone() };
                lib.albums.push(Album { key, title, artist: String::new(), dir: folders::path(Folder::Music).join(&dir), tracks: Vec::new() });
                lib.albums.len() - 1
            });
            lib.albums[n].tracks.push(i);
        }
        for a in lib.albums.iter_mut() {
            a.tracks.sort_by(|&x, &y| {
                let (p, q) = (&tracks[x], &tracks[y]);
                (p.disc, p.no, fold(&p.title)).cmp(&(q.disc, q.no, fold(&q.title)))
            });
            let first = &tracks[a.tracks[0]];
            let mut artists: HashMap<&str, usize> = HashMap::new();
            for &t in &a.tracks {
                *artists.entry(tracks[t].artist.as_str()).or_default() += 1;
            }
            a.artist = if !first.album_artist.is_empty() {
                first.album_artist.clone()
            } else if artists.len() > 2 {
                t!("music.various").into()
            } else {
                artists.into_iter().max_by_key(|x| x.1).map(|x| x.0.to_string()).unwrap_or_default()
            };
        }
        lib.albums.sort_by(|a, b| (fold(&a.artist), fold(&a.title)).cmp(&(fold(&b.artist), fold(&b.title))));
        for (ai, a) in lib.albums.iter().enumerate() {
            for &t in &a.tracks {
                lib.album_of[t] = ai;
            }
        }
        let mut by_artist: HashMap<String, (String, Vec<usize>)> = HashMap::new();
        for (i, t) in tracks.iter().enumerate() {
            let name = if t.artist.is_empty() { t!("music.unknown_artist").to_string() } else { t.artist.clone() };
            by_artist.entry(fold(&name)).or_insert_with(|| (name, Vec::new())).1.push(i);
        }
        lib.artists = by_artist.into_values().collect();
        lib.artists.sort_by_key(|a| fold(&a.0));
        for a in lib.artists.iter_mut() {
            a.1.sort_by_key(|&i| (lib.album_of[i], tracks[i].disc, tracks[i].no));
        }
        lib.songs = (0..tracks.len()).collect();
        lib.songs.sort_by_key(|&i| fold(&tracks[i].title));
        lib.by_rel = tracks.iter().enumerate().map(|(i, t)| (t.rel.clone(), i)).collect();
        lib.tracks = tracks;
        lib
    }
}

pub struct Scan {
    pub done: Arc<AtomicUsize>,
    pub total: Arc<AtomicUsize>,
    rx: Receiver<Library>,
}

impl Scan {
    pub fn start() -> Scan {
        let done = Arc::new(AtomicUsize::new(0));
        let total = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = channel();
        let (d, tt) = (done.clone(), total.clone());
        let _ = std::thread::Builder::new().name("music-scan".into()).spawn(move || {
            let root = folders::path(Folder::Music);
            let mut files = Vec::new();
            walk(&root, &mut files);
            tt.store(files.len(), Ordering::Relaxed);
            let old = load_index();
            let mut tracks = Vec::with_capacity(files.len());
            for p in &files {
                let rel = p.strip_prefix(&root).unwrap_or(p).to_string_lossy().to_string();
                let t = match old.get(&rel) {
                    Some(t) if t.stamp == stamp(p) => t.clone(),
                    _ => read_track(p, rel),
                };
                tracks.push(t);
                d.fetch_add(1, Ordering::Relaxed);
            }
            save_index(&tracks);
            let lib = Library::build(tracks);
            let covers: Vec<(String, PathBuf, Vec<PathBuf>)> =
                lib.albums.iter().map(|a| (a.key.clone(), a.dir.clone(), a.tracks.iter().filter(|&&t| lib.tracks[t].art).map(|&t| lib.tracks[t].path()).take(2).collect())).collect();
            let _ = tx.send(lib);
            // covers after the list is on screen: the grid fills in as they come
            for (key, dir, with_art) in covers {
                make_cover(&key, &dir, &with_art);
            }
        });
        Scan { done, total, rx }
    }
    pub fn poll(&self) -> Option<Library> {
        self.rx.try_recv().ok()
    }
}

// ------------------------------------------------------------------ covers
fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// Cached square cover of an album at 280, 132 or 56 px.
pub fn cover_path(key: &str, size: i32) -> PathBuf {
    data_dir().join("art").join(format!("{:016x}_{size}.qoi", hash(key)))
}

fn folder_image(dir: &Path) -> Option<PathBuf> {
    let mut imgs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e.to_string_lossy().to_lowercase()).is_some_and(|e| e == "jpg" || e == "jpeg" || e == "png"))
        .collect();
    imgs.sort();
    let rank = |p: &PathBuf| {
        let n = p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        ["cover", "folder", "front", "album", "albumart"].iter().position(|k| n.starts_with(k)).unwrap_or(9)
    };
    imgs.into_iter().min_by_key(rank)
}

fn embedded_image(p: &Path) -> Option<Vec<u8>> {
    let mut fmt = probe(p)?;
    let mut md = fmt.metadata();
    let rev = md.skip_to_latest().cloned().or_else(|| md.current().cloned())?;
    let vis = &rev.media.visuals;
    let v = vis.iter().find(|v| v.usage == Some(StandardVisualKey::FrontCover)).or_else(|| vis.first())?;
    Some(v.data.to_vec())
}

fn make_cover(key: &str, dir: &Path, with_art: &[PathBuf]) {
    if cover_path(key, 56).exists() {
        return;
    }
    let img = folder_image(dir)
        .and_then(|p| image::open(p).ok())
        .or_else(|| with_art.iter().find_map(|t| embedded_image(t).and_then(|d| image::load_from_memory(&d).ok())));
    let Some(img) = img else { return };
    let (w, h) = (img.width(), img.height());
    let s = w.min(h);
    let sq = img.crop_imm((w - s) / 2, (h - s) / 2, s, s).resize_exact(280, 280, image::imageops::FilterType::Triangle).to_rgba8();
    let big = Surface::from_rgba(sq.as_raw(), 280, 280);
    let _ = std::fs::create_dir_all(data_dir().join("art"));
    let _ = big.save_qoi(&cover_path(key, 280));
    let _ = big.scaled(132, 132).save_qoi(&cover_path(key, 132));
    let _ = big.scaled(56, 56).save_qoi(&cover_path(key, 56));
}

// ------------------------------------------------------------------ lyrics
#[derive(Clone, Debug)]
pub struct Word {
    pub t: f32,
    pub end: f32,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub t: f32,
    pub end: f32,
    pub text: String,
    /// empty when the file only times whole lines
    pub words: Vec<Word>,
}

#[derive(Clone, Debug)]
pub enum Lyrics {
    Synced(Vec<Line>),
    Plain(Vec<String>),
}

fn parse_stamp(s: &str) -> Option<f32> {
    // mm:ss(.xx) or mm:ss:xx
    let (m, rest) = s.split_once(':')?;
    let m: f32 = m.trim().parse().ok()?;
    let rest = rest.replacen(':', ".", 1);
    let sec: f32 = rest.trim().parse().ok()?;
    Some(m * 60.0 + sec)
}

/// LRC with optional word timing: `[00:12.30]<00:12.30>Hel<00:12.60>lo`, or
/// `[00:12.30]Hello <00:12.90>world`, plus `[offset:+250]`.
pub fn parse_lrc(src: &str) -> Option<Vec<Line>> {
    let mut offset = 0.0f32;
    let mut lines: Vec<Line> = Vec::new();
    for raw in src.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(r) = rest.strip_prefix('[') {
            let Some((tag, after)) = r.split_once(']') else { break };
            if let Some(t) = parse_stamp(tag) {
                times.push(t);
            } else if let Some(o) = tag.strip_prefix("offset:") {
                offset = o.trim().parse::<f32>().unwrap_or(0.0) / 1000.0;
            }
            rest = after;
        }
        if times.is_empty() {
            continue;
        }
        // words
        let mut words = Vec::new();
        let mut text = String::new();
        let mut cur_t: Option<f32> = None;
        let mut buf = String::new();
        let mut s = rest;
        let mut timed = false;
        while !s.is_empty() {
            if let Some(r) = s.strip_prefix('<') {
                if let Some((tag, after)) = r.split_once('>') {
                    if let Some(t) = parse_stamp(tag) {
                        timed = true;
                        if !buf.is_empty() {
                            words.push(Word { t: cur_t.unwrap_or(f32::NAN), end: t, text: std::mem::take(&mut buf) });
                        }
                        cur_t = Some(t);
                        s = after;
                        continue;
                    }
                }
            }
            let ch = s.chars().next().unwrap();
            buf.push(ch);
            text.push(ch);
            s = &s[ch.len_utf8()..];
        }
        if !buf.is_empty() {
            words.push(Word { t: cur_t.unwrap_or(f32::NAN), end: f32::NAN, text: buf });
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        for &t in &times {
            let t = (t - offset).max(0.0);
            let mut ws = if timed { words.clone() } else { Vec::new() };
            let shift = t - (times[0] - offset).max(0.0);
            for w in ws.iter_mut() {
                if w.t.is_nan() {
                    w.t = times[0];
                }
                w.t = (w.t - offset).max(0.0) + if times.len() > 1 { shift } else { 0.0 };
                if !w.end.is_nan() {
                    w.end = (w.end - offset).max(0.0) + if times.len() > 1 { shift } else { 0.0 };
                }
            }
            lines.push(Line { t, end: f32::NAN, text: text.clone(), words: ws });
        }
    }
    if lines.is_empty() {
        return None;
    }
    lines.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    for i in 0..lines.len() {
        let next = lines.get(i + 1).map(|l| l.t).unwrap_or(lines[i].t + 6.0);
        let last_word_end = lines[i].words.last().map(|w| w.end).filter(|e| !e.is_nan());
        let l = &mut lines[i];
        // a line ends with its last word, or when the next one starts (not later than 8 s)
        l.end = last_word_end.unwrap_or(next.min(l.t + 8.0)).min(next).max(l.t + 0.3);
        let n = l.words.len();
        for j in 0..n {
            if l.words[j].end.is_nan() || l.words[j].end <= l.words[j].t {
                let nt = l.words.get(j + 1).map(|w| w.t).unwrap_or(l.end);
                l.words[j].end = nt.max(l.words[j].t + 0.05);
            }
        }
        // drop empty lines that only mark a pause; they become interludes
    }
    lines.retain(|l| !l.text.trim().is_empty());
    Some(lines)
}

/// Lyrics for a track: a .lrc next to it, else the file's own lyrics tag.
pub fn lyrics_for(p: &Path) -> Option<Lyrics> {
    for ext in ["lrc", "LRC"] {
        if let Some(s) = read_string(&p.with_extension(ext)) {
            if let Some(l) = parse_lrc(&s) {
                return Some(Lyrics::Synced(l));
            }
            let plain: Vec<String> = s.lines().map(|l| l.trim().to_string()).collect();
            if plain.iter().any(|l| !l.is_empty()) {
                return Some(Lyrics::Plain(plain));
            }
        }
    }
    let mut fmt = probe(p)?;
    let mut md = fmt.metadata();
    let rev = md.skip_to_latest().cloned().or_else(|| md.current().cloned())?;
    let text = rev.media.tags.iter().find_map(|t| match &t.std {
        Some(StandardTag::Lyrics(s)) => Some(s.to_string()),
        _ => None,
    })?;
    if let Some(l) = parse_lrc(&text) {
        return Some(Lyrics::Synced(l));
    }
    let plain: Vec<String> = text.lines().map(|l| l.trim().to_string()).collect();
    plain.iter().any(|l| !l.is_empty()).then_some(Lyrics::Plain(plain))
}

// ------------------------------------------------------------------ stats, liked, smart shuffle
#[derive(Default)]
pub struct Stats {
    /// rel -> (plays, last played epoch)
    pub plays: HashMap<String, (u32, i64)>,
    pub liked: HashSet<String>,
}

impl Stats {
    pub fn load() -> Stats {
        let mut s = Stats::default();
        if let Some(t) = read_string(&data_dir().join("stats.tsv")) {
            for l in t.lines() {
                let f: Vec<&str> = l.split('\t').collect();
                if f.len() == 3 {
                    s.plays.insert(f[0].into(), (f[1].parse().unwrap_or(0), f[2].parse().unwrap_or(0)));
                }
            }
        }
        if let Some(t) = read_string(&data_dir().join("liked.txt")) {
            s.liked = t.lines().filter(|l| !l.is_empty()).map(|l| l.to_string()).collect();
        }
        s
    }
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        let mut t = String::new();
        for (k, (n, last)) in &self.plays {
            t.push_str(&format!("{}\t{n}\t{last}\n", clean(k)));
        }
        write_str(&data_dir().join("stats.tsv"), &t);
        let mut l: Vec<&String> = self.liked.iter().collect();
        l.sort();
        write_str(&data_dir().join("liked.txt"), &l.iter().map(|s| format!("{s}\n")).collect::<String>());
    }
    pub fn played(&mut self, rel: &str) {
        let e = self.plays.entry(rel.to_string()).or_default();
        e.0 += 1;
        e.1 = now_epoch();
    }
}

fn rnd(state: &mut u64) -> f64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 11) as f64 / (1u64 << 53) as f64
}

/// Shuffle that feels random to people: liked songs come up more often, songs
/// heard in the last hours wait their turn, and the same artist or album never
/// plays twice in a row when there is anything else.
pub fn smart_shuffle(lib: &Library, ids: &[usize], stats: &Stats, first: Option<usize>) -> Vec<usize> {
    let now = now_epoch();
    let mut seed = (crate::util::now_ms() as u64).wrapping_mul(0x9E3779B97F4A7C15) | 1;
    let mut keyed: Vec<(f64, usize)> = ids
        .iter()
        .filter(|&&i| Some(i) != first)
        .map(|&i| {
            let t = &lib.tracks[i];
            let mut w = 1.0f64;
            if stats.liked.contains(&t.rel) {
                w *= 1.8;
            }
            match stats.plays.get(&t.rel) {
                None => w *= 1.25,
                Some(&(_, last)) => {
                    let h = (now - last) / 3600;
                    if h < 6 {
                        w *= 0.12;
                    } else if h < 48 {
                        w *= 0.45;
                    }
                }
            }
            (-rnd(&mut seed).max(1e-12).ln() / w, i)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<usize> = first.into_iter().chain(keyed.into_iter().map(|k| k.1)).collect();
    for i in 1..out.len() {
        let prev = &lib.tracks[out[i - 1]];
        let clash = |t: &Track| (!t.artist.is_empty() && t.artist == prev.artist) || (!t.album.is_empty() && t.album == prev.album);
        if clash(&lib.tracks[out[i]]) {
            if let Some(j) = (i + 1..out.len()).find(|&j| !clash(&lib.tracks[out[j]])) {
                out[i..=j].rotate_right(1);
            }
        }
    }
    out
}

// ------------------------------------------------------------------ player
pub enum Cmd {
    Load { queue: Vec<PathBuf>, index: usize, start: f64, play: bool },
    Toggle,
    Next,
    Prev,
    Seek(f64),
    Dsp(DspCfg),
    Repeat(u8),
    Usb(bool),
    Stop,
}

#[derive(Clone, Default)]
pub struct Status {
    pub playing: bool,
    pub queue: Arc<Vec<PathBuf>>,
    pub index: usize,
    pub pos: f64,
    pub dur: f64,
    /// output: card name, rate, bits; source: rate, bits
    pub out_name: String,
    pub out_usb: bool,
    pub out_rate: u32,
    pub out_bits: u32,
    pub src_rate: u32,
    pub src_bits: u32,
    pub lossy: bool,
    pub bitperfect: bool,
    pub error: Option<String>,
    /// bumps when the track changes
    pub track_gen: u64,
}

impl Status {
    pub fn current(&self) -> Option<&PathBuf> {
        self.queue.get(self.index)
    }
}

/// The last moments of audio for the visualizer, lined up with what is heard.
pub struct Scope {
    pub want: AtomicBool,
    inner: Mutex<(Vec<f32>, u64, u32, u32)>, // ring, frames pushed, rate, delay
}

const RING: usize = 1 << 14;

impl Scope {
    fn push(&self, mono: &[f32], delay: u32, rate: u32) {
        let mut g = self.inner.lock().unwrap();
        let start = g.1;
        for (k, &v) in mono.iter().enumerate() {
            let i = ((start + k as u64) as usize) & (RING - 1);
            g.0[i] = v;
        }
        g.1 += mono.len() as u64;
        g.2 = rate;
        g.3 = delay;
    }
    /// `n` samples ending at what the listener hears now.
    pub fn window(&self, n: usize) -> (Vec<f32>, u32) {
        let g = self.inner.lock().unwrap();
        let end = g.1.saturating_sub(g.3 as u64);
        let n = n.min(RING / 2);
        let v = (0..n).map(|k| if end >= (n - k) as u64 { g.0[((end - (n - k) as u64) as usize) & (RING - 1)] } else { 0.0 }).collect();
        (v, g.2.max(1))
    }
}

pub struct Player {
    tx: Sender<Cmd>,
    pub status: Arc<Mutex<Status>>,
    pub scope: Arc<Scope>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Player {
    pub fn new(dsp: DspCfg, repeat: u8, usb: bool) -> Player {
        let (tx, rx) = channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let scope = Arc::new(Scope { want: AtomicBool::new(false), inner: Mutex::new((vec![0.0; RING], 0, 44100, 0)) });
        let (st, sc) = (status.clone(), scope.clone());
        let thread = std::thread::Builder::new().name("player".into()).spawn(move || {
            let mut w = Worker { rx, st, scope: sc, dsp: Dsp::new(dsp, 44100), repeat, usb, src: None, out: None, queue: Arc::new(Vec::new()), index: 0, playing: false, caps: HashMap::new(), card_check: Instant::now(), bufs: Bufs::default() };
            w.run();
        });
        Player { tx, status, scope, thread: thread.ok() }
    }
    /// Wait (at most ~1 s) for the worker to close the sound device.
    pub fn join(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
        if let Some(t) = self.thread.take() {
            let until = Instant::now() + std::time::Duration::from_millis(1000);
            while !t.is_finished() && Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
    }
}

struct Src {
    fmt: Box<dyn FormatReader>,
    dec: Box<dyn AudioDecoder>,
    id: u32,
    tb: Option<TimeBase>,
    rate: u32,
    ch: usize,
    bits: u32,
    lossy: bool,
    dur: f64,
    pos: f64,
}

fn open_src(p: &Path) -> Result<Src, String> {
    let fmt = probe(p).ok_or("unsupported file")?;
    let tr = fmt.default_track(TrackType::Audio).ok_or("no audio")?;
    let params = tr.codec_params.as_ref().and_then(|c| c.audio()).ok_or("no audio")?.clone();
    let dec = symphonia::default::get_codecs().make_audio_decoder(&params, &AudioDecoderOptions::default()).map_err(|e| e.to_string())?;
    let rate = params.sample_rate.unwrap_or(44100);
    let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    // m4a: ALAC states its bit depth, AAC does not
    let lossy = matches!(ext.as_str(), "mp3" | "ogg" | "oga") || (ext == "m4a" && params.bits_per_sample.is_none());
    let dur = tr.num_frames.map(|n| secs(tr.time_base, n, rate)).unwrap_or(0.0);
    Ok(Src {
        id: tr.id,
        tb: tr.time_base,
        rate,
        ch: params.channels.as_ref().map(|c| c.count()).unwrap_or(2).max(1),
        bits: params.bits_per_sample.unwrap_or(if lossy { 0 } else { 16 }),
        lossy,
        dur,
        pos: 0.0,
        fmt,
        dec,
    })
}

enum Sink {
    Pcm(Pcm),
    /// on the PC: keeps time without touching its sound card
    Fake { t0: Instant, frames: u64, rate: u32, fmt: Fmt },
}

impl Sink {
    fn rate(&self) -> u32 {
        match self {
            Sink::Pcm(p) => p.rate,
            Sink::Fake { rate, .. } => *rate,
        }
    }
    fn fmt(&self) -> Fmt {
        match self {
            Sink::Pcm(p) => p.fmt,
            Sink::Fake { fmt, .. } => *fmt,
        }
    }
    fn card(&self) -> Option<&Card> {
        match self {
            Sink::Pcm(p) => Some(&p.card),
            Sink::Fake { .. } => None,
        }
    }
    fn write(&mut self, data: &[u8]) -> Result<(), String> {
        match self {
            Sink::Pcm(p) => p.write(data),
            Sink::Fake { t0, frames, rate, fmt } => {
                *frames += (data.len() / (fmt.bytes() * 2)) as u64;
                let ahead = *frames as f64 / *rate as f64 - t0.elapsed().as_secs_f64();
                if ahead > 0.15 {
                    std::thread::sleep(Duration::from_secs_f64(ahead - 0.15));
                }
                Ok(())
            }
        }
    }
    fn delay(&self) -> u32 {
        match self {
            Sink::Pcm(p) => p.delay(),
            Sink::Fake { t0, frames, rate, .. } => (*frames as f64 - t0.elapsed().as_secs_f64() * *rate as f64).max(0.0) as u32,
        }
    }
    fn pause(&mut self, on: bool) {
        match self {
            Sink::Pcm(p) => p.pause(on),
            Sink::Fake { t0, frames, rate, .. } => {
                if !on {
                    // restart the clock where the music stopped
                    let played = (*frames as f64 / *rate as f64).min(t0.elapsed().as_secs_f64());
                    *frames = (played * *rate as f64) as u64;
                    *t0 = Instant::now() - Duration::from_secs_f64(played);
                }
            }
        }
    }
    fn flush(&mut self) {
        match self {
            Sink::Pcm(p) => p.flush(),
            Sink::Fake { t0, frames, .. } => {
                *t0 = Instant::now();
                *frames = 0;
            }
        }
    }
    fn drain(&mut self) {
        if let Sink::Pcm(p) = self {
            p.drain();
        }
    }
}

#[derive(Default)]
struct Bufs {
    i16: Vec<i16>,
    i32: Vec<i32>,
    f32: Vec<f32>,
    st_i16: Vec<i16>,
    st_i32: Vec<i32>,
    st_f32: Vec<f32>,
    bytes: Vec<u8>,
    mono: Vec<f32>,
}

/// Any channel count to stereo: mono doubled, extra channels folded in.
fn to_stereo<T: Copy>(src: &[T], ch: usize, out: &mut Vec<T>, mix: impl Fn(T, T) -> T) {
    out.clear();
    if ch == 2 {
        out.extend_from_slice(src);
        return;
    }
    for f in src.chunks_exact(ch) {
        if ch == 1 {
            out.push(f[0]);
            out.push(f[0]);
        } else {
            out.push(mix(f[0], f[2.min(ch - 1)]));
            out.push(f[1]);
        }
    }
}

struct Worker {
    rx: Receiver<Cmd>,
    st: Arc<Mutex<Status>>,
    scope: Arc<Scope>,
    dsp: Dsp,
    repeat: u8,
    usb: bool,
    src: Option<Src>,
    out: Option<Sink>,
    queue: Arc<Vec<PathBuf>>,
    index: usize,
    playing: bool,
    caps: HashMap<u32, (Vec<Fmt>, u32, u32)>,
    card_check: Instant,
    bufs: Bufs,
}

impl Worker {
    fn run(&mut self) {
        let mut idle_since = Instant::now();
        loop {
            let cmd = if self.playing && self.src.is_some() {
                self.rx.try_recv().ok()
            } else {
                match self.rx.recv_timeout(Duration::from_secs(15)) {
                    Ok(c) => Some(c),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        // paused for a while: give the sound card back (UI sounds, power)
                        if self.out.is_some() && idle_since.elapsed() > Duration::from_secs(15) {
                            self.out = None;
                        }
                        continue;
                    }
                    Err(_) => return,
                }
            };
            if let Some(c) = cmd {
                match c {
                    Cmd::Stop => {
                        self.set_playing(false);
                        return;
                    }
                    c => self.command(c),
                }
                if !self.playing {
                    idle_since = Instant::now();
                }
                continue;
            }
            self.step();
        }
    }

    fn set_playing(&mut self, on: bool) {
        self.playing = on;
        let flag = paths().tmp.join("music");
        if on {
            write_str(&flag, "1");
        } else {
            let _ = std::fs::remove_file(flag);
        }
        self.st.lock().unwrap().playing = on;
    }

    fn command(&mut self, c: Cmd) {
        match c {
            Cmd::Load { queue, index, start, play } => {
                self.queue = Arc::new(queue);
                self.index = index.min(self.queue.len().saturating_sub(1));
                if let Some(o) = self.out.as_mut() {
                    o.flush();
                }
                self.open_index(start);
                self.set_playing(play && self.src.is_some());
            }
            Cmd::Toggle => {
                if self.src.is_none() && !self.queue.is_empty() {
                    self.open_index(0.0);
                }
                let on = !self.playing && self.src.is_some();
                if let Some(o) = self.out.as_mut() {
                    o.pause(!on);
                }
                self.set_playing(on);
            }
            Cmd::Next => {
                if self.index + 1 < self.queue.len() || self.repeat == 1 {
                    self.index = (self.index + 1) % self.queue.len().max(1);
                    if let Some(o) = self.out.as_mut() {
                        o.flush();
                    }
                    self.open_index(0.0);
                }
            }
            Cmd::Prev => {
                let pos = self.st.lock().unwrap().pos;
                if pos > 3.0 || self.index == 0 {
                    self.seek(0.0);
                } else {
                    self.index -= 1;
                    if let Some(o) = self.out.as_mut() {
                        o.flush();
                    }
                    self.open_index(0.0);
                }
            }
            Cmd::Seek(t) => self.seek(t),
            Cmd::Dsp(cfg) => {
                let rate = self.out.as_ref().map(|o| o.rate()).unwrap_or(44100);
                let neutral_before = self.dsp.cfg.neutral();
                self.dsp.set(cfg, rate);
                // bit-perfect on/off can change the best output format
                if neutral_before != self.dsp.cfg.neutral() && self.src.is_some() {
                    let pos = self.st.lock().unwrap().pos;
                    self.out = None;
                    self.seek(pos);
                }
                self.publish();
            }
            Cmd::Repeat(r) => self.repeat = r,
            Cmd::Usb(on) => {
                if on != self.usb {
                    self.usb = on;
                    self.reroute();
                }
            }
            Cmd::Stop => {}
        }
    }

    fn reroute(&mut self) {
        if self.src.is_some() {
            let pos = self.st.lock().unwrap().pos;
            self.out = None;
            self.seek(pos);
        }
    }

    fn seek(&mut self, t: f64) {
        let Some(s) = self.src.as_mut() else { return };
        let t = t.clamp(0.0, (s.dur - 0.5).max(0.0));
        let to = SeekTo::Time { time: Time::try_from_secs_f64(t).unwrap_or(Time::ZERO), track_id: Some(s.id) };
        match s.fmt.seek(SeekMode::Accurate, to) {
            Ok(done) => {
                s.dec.reset();
                s.pos = secs(s.tb, done.actual_ts.get().max(0) as u64, s.rate);
            }
            Err(_) => {
                // some files can't seek: start over and skip forward
                let path = self.queue[self.index].clone();
                if let Ok(n) = open_src(&path) {
                    self.src = Some(n);
                }
            }
        }
        if let Some(o) = self.out.as_mut() {
            o.flush();
        }
        let mut st = self.st.lock().unwrap();
        st.pos = t;
    }

    fn open_index(&mut self, start: f64) {
        let Some(path) = self.queue.get(self.index).cloned() else {
            self.src = None;
            return;
        };
        match open_src(&path) {
            Ok(s) => {
                self.src = Some(s);
                if start > 0.5 {
                    self.seek(start);
                }
                let mut st = self.st.lock().unwrap();
                st.error = None;
                st.track_gen += 1;
            }
            Err(e) => {
                crate::logln!("music: {}: {e}", path.display());
                self.src = None;
                self.st.lock().unwrap().error = Some(e);
            }
        }
        self.publish();
    }

    /// Best output for the current source on the chosen card.
    fn ensure_out(&mut self) -> Result<(), String> {
        let s = self.src.as_ref().ok_or("no source")?;
        let neutral = self.dsp.cfg.neutral();
        if paths().host {
            let fmt = if s.bits > 16 || s.lossy || !neutral { Fmt::S32 } else { Fmt::S16 };
            let ok = matches!(&self.out, Some(o) if o.rate() == s.rate && o.fmt() == fmt);
            if !ok {
                self.out = Some(Sink::Fake { t0: Instant::now(), frames: 0, rate: s.rate, fmt });
                self.publish();
            }
            return Ok(());
        }
        let card = audio::output_card(self.usb).ok_or("no sound card")?;
        let caps = self.caps.entry(card.index).or_insert_with(|| audio::caps(&card).unwrap_or((vec![Fmt::S16], 8000, 192000))).clone();
        // 16-bit lossless goes out as 16-bit (bit-perfect); everything else gets the deepest format
        let want: Vec<Fmt> = if neutral && !s.lossy && s.bits <= 16 && caps.0.contains(&Fmt::S16) {
            vec![Fmt::S16]
        } else {
            caps.0.clone()
        };
        if let Some(o) = &self.out {
            if o.rate() == s.rate && want.first() == Some(&o.fmt()) && o.card() == Some(&card) {
                return Ok(());
            }
            if let Some(Sink::Pcm(p)) = self.out.as_mut() {
                p.drain();
            }
        }
        self.out = None;
        let mut last = String::new();
        for fmt in want.iter().chain([Fmt::S16].iter()) {
            crate::hw::sounds_release();
            match Pcm::open(&card, s.rate, 2, *fmt) {
                Ok(p) => {
                    if card.usb {
                        audio::usb_volume(&card, crate::hw::volume_level() * 5);
                    }
                    self.out = Some(Sink::Pcm(p));
                    self.publish();
                    return Ok(());
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn publish(&mut self) {
        let mut st = self.st.lock().unwrap();
        st.queue = self.queue.clone();
        st.index = self.index;
        if let Some(s) = &self.src {
            st.dur = s.dur;
            st.src_rate = s.rate;
            st.src_bits = s.bits;
            st.lossy = s.lossy;
        }
        if let Some(o) = &self.out {
            st.out_rate = o.rate();
            st.out_bits = o.fmt().depth();
            st.out_name = o.card().map(|c| c.name.clone()).unwrap_or_else(|| "PC".into());
            st.out_usb = o.card().is_some_and(|c| c.usb);
            let s_bits = self.src.as_ref().map(|s| s.bits).unwrap_or(16);
            // surround is mixed down to two channels: never bit-perfect
            let s_ch = self.src.as_ref().map(|s| s.ch).unwrap_or(2);
            st.bitperfect = self.dsp.cfg.neutral() && !st.lossy && s_ch <= 2 && st.out_rate == st.src_rate && (o.fmt() == Fmt::S16 && s_bits <= 16 || o.fmt() != Fmt::S16);
        }
    }

    fn advance(&mut self) {
        let next = if self.repeat == 2 {
            Some(self.index)
        } else if self.index + 1 < self.queue.len() {
            Some(self.index + 1)
        } else if self.repeat == 1 && !self.queue.is_empty() {
            Some(0)
        } else {
            None
        };
        match next {
            Some(i) => {
                self.index = i;
                self.open_index(0.0); // the output stays open when the format matches: gapless
            }
            None => {
                if let Some(o) = self.out.as_mut() {
                    o.drain();
                }
                self.index = 0;
                self.open_index(0.0);
                self.set_playing(false);
            }
        }
    }

    fn step(&mut self) {
        // a USB DAC plugged in or pulled out while playing
        if self.card_check.elapsed() > Duration::from_secs(2) && !paths().host {
            self.card_check = Instant::now();
            let want = audio::output_card(self.usb);
            let have = self.out.as_ref().and_then(|o| o.card().cloned());
            if have.is_some() && want.as_ref().map(|c| c.index) != have.as_ref().map(|c| c.index) {
                self.reroute();
            }
        }
        if let Err(e) = self.ensure_out() {
            crate::logln!("music: output: {e}");
            self.st.lock().unwrap().error = Some(e);
            self.set_playing(false);
            return;
        }
        let Some(s) = self.src.as_mut() else { return };
        let packet = match s.fmt.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => return self.advance(),
            Err(SymError::ResetRequired) => {
                s.dec.reset();
                return;
            }
            Err(SymError::IoError(_)) => return self.advance(),
            Err(e) => {
                crate::logln!("music: read: {e}");
                return self.advance();
            }
        };
        if packet.track_id != s.id {
            return;
        }
        let pts = secs(s.tb, packet.pts.get().max(0) as u64, s.rate);
        let buf = match s.dec.decode(&packet) {
            Ok(b) => b,
            Err(SymError::DecodeError(_)) => return,
            Err(e) => {
                crate::logln!("music: decode: {e}");
                return self.advance();
            }
        };
        let ch = buf.spec().channels().count().max(1);
        let frames = buf.frames();
        if frames == 0 {
            return;
        }
        let out = self.out.as_mut().unwrap();
        let ofmt = out.fmt();
        let neutral = self.dsp.cfg.neutral();
        let b = &mut self.bufs;
        let want_scope = self.scope.want.load(Ordering::Relaxed);
        if neutral && ofmt == Fmt::S16 {
            b.i16.resize(frames * ch, 0);
            buf.copy_to_slice_interleaved(&mut b.i16[..]);
            to_stereo(&b.i16, ch, &mut b.st_i16, |a, c| ((a as i32 + c as i32) / 2) as i16);
            b.bytes.clear();
            b.st_i16.iter().for_each(|v| b.bytes.extend_from_slice(&v.to_le_bytes()));
            if want_scope {
                b.mono.clear();
                b.mono.extend(b.st_i16.chunks_exact(2).map(|f| (f[0] as f32 + f[1] as f32) / 65536.0));
            }
        } else if neutral && !s.lossy {
            b.i32.resize(frames * ch, 0);
            buf.copy_to_slice_interleaved(&mut b.i32[..]);
            to_stereo(&b.i32, ch, &mut b.st_i32, |a, c| ((a as i64 + c as i64) / 2) as i32);
            audio::pack_i32(&b.st_i32, ofmt, &mut b.bytes);
            if want_scope {
                b.mono.clear();
                b.mono.extend(b.st_i32.chunks_exact(2).map(|f| (f[0] as f64 + f[1] as f64) as f32 / 4294967296.0));
            }
        } else {
            b.f32.resize(frames * ch, 0.0);
            buf.copy_to_slice_interleaved(&mut b.f32[..]);
            to_stereo(&b.f32, ch, &mut b.st_f32, |a, c| (a + c) * 0.5);
            if !neutral {
                self.dsp.set(self.dsp.cfg.clone(), s.rate);
                self.dsp.process(&mut b.st_f32, 2);
            }
            if ofmt == Fmt::S16 {
                self.dsp.to_s16(&b.st_f32, &mut b.bytes);
            } else {
                audio::f32_to_i32(&b.st_f32, &mut b.st_i32);
                audio::pack_i32(&b.st_i32, ofmt, &mut b.bytes);
            }
            if want_scope {
                b.mono.clear();
                b.mono.extend(b.st_f32.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5));
            }
        }
        s.pos = pts + frames as f64 / s.rate as f64;
        if let Err(e) = out.write(&b.bytes) {
            crate::logln!("music: {e}");
            // a DAC pulled out: stop like a phone does, continue on the speaker when asked
            self.out = None;
            self.set_playing(false);
            self.st.lock().unwrap().error = Some(t!("music.dac_gone").into());
            return;
        }
        let delay = out.delay();
        if want_scope {
            self.scope.push(&b.mono, delay, s.rate);
        }
        let heard = (s.pos - delay as f64 / out.rate() as f64).max(0.0);
        self.st.lock().unwrap().pos = heard;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lrc_words() {
        let src = "[00:01.00]<00:01.00>Hel<00:01.40>lo <00:01.80>world\n[00:04.00]Second line\n";
        let l = super::parse_lrc(src).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].words.len(), 3);
        for x in &l {
            println!("{:6.2}-{:6.2} {:?} words={}", x.t, x.end, x.text, x.words.len());
        }
    }
}
