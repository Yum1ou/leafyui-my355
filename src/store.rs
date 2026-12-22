//! The game store: PortMaster's catalog (ports.json from its latest release),
//! kept on the card so it can be browsed offline, screenshots fetched as they
//! are looked at, and downloads (the port, plus any runtime it needs) that end
//! in the normal installer.
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::util::{now_epoch, paths};

const CATALOG_URL: &str = "https://github.com/PortsMaster/PortMaster-New/releases/latest/download/ports.json";
const IMG_BASE: &str = "https://raw.githubusercontent.com/PortsMaster/PortMaster-New/main/ports";
/// refresh the catalog when it's older than this
const MAX_AGE: i64 = 12 * 3600;

#[derive(Clone, Debug, Default)]
pub struct Item {
    /// folder name in PortMaster's repo (zip name without .zip)
    pub id: String,
    pub zip: String,
    pub title: String,
    pub desc: String,
    pub inst: String,
    pub genres: Vec<String>,
    pub porter: String,
    pub rtr: bool,
    pub runtime: Vec<String>,
    pub size: u64,
    pub url: String,
    pub md5: String,
    pub added: String,
    pub updated: String,
    pub screenshot: String,
    /// folders and scripts it installs (to see if it is installed)
    pub items: Vec<String>,
    pub needs_power: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Util {
    pub size: u64,
    pub url: String,
    pub md5: String,
}

pub struct Catalog {
    pub items: Vec<Item>,
    pub utils: std::collections::HashMap<String, Util>,
    /// when it was downloaded (epoch s)
    pub fetched: i64,
}

pub fn dir() -> PathBuf {
    paths().sys.join("data/store")
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(10))
        .timeout_read(std::time::Duration::from_secs(30))
        .user_agent("LeafyUI")
        .build()
}

fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(s).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

/// Only what runs here: aarch64 or armhf (the compat layer has 32-bit
/// libraries), not x86 only, nothing that says it won't work on this device.
fn fits(a: &Value) -> bool {
    let arch: Vec<String> = a["arch"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if !arch.is_empty() && !arch.iter().any(|x| x == "aarch64" || x == "armhf") {
        return false;
    }
    let reqs: Vec<String> = a["reqs"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    !reqs.iter().any(|r| r == "x86_64" || r == "ultra" || r == "opengl")
}

pub fn parse(data: &str, fetched: i64) -> Option<Catalog> {
    let v: Value = serde_json::from_str(data).ok()?;
    let mut items = Vec::new();
    for (zip, p) in v["ports"].as_object()? {
        let a = &p["attr"];
        if !fits(a) {
            continue;
        }
        let src = &p["source"];
        let id = zip.trim_end_matches(".zip").to_string();
        items.push(Item {
            title: s(&a["title"]).trim().to_string(),
            desc: s(&a["desc"]),
            inst: s(&a["inst"]),
            genres: a["genres"].as_array().map(|g| g.iter().filter_map(|x| x.as_str().map(|x| x.to_lowercase())).collect()).unwrap_or_default(),
            porter: s(&a["porter"]),
            rtr: a["rtr"].as_bool().unwrap_or(false),
            runtime: a["runtime"].as_array().map(|g| g.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_else(|| {
                let r = s(&a["runtime"]);
                if r.is_empty() {
                    vec![]
                } else {
                    vec![r]
                }
            }),
            size: src["size"].as_u64().unwrap_or(0),
            url: s(&src["url"]),
            md5: s(&src["md5"]),
            added: s(&src["date_added"]),
            updated: s(&src["date_updated"]),
            screenshot: s(&a["image"]["screenshot"]),
            items: p["items"].as_array().map(|g| g.iter().filter_map(|x| x.as_str().map(|x| x.trim_end_matches('/').to_string())).collect()).unwrap_or_default(),
            needs_power: a["reqs"].as_array().is_some_and(|r| r.iter().any(|x| x.as_str() == Some("power"))),
            zip: zip.clone(),
            id,
        });
    }
    items.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    let mut utils = std::collections::HashMap::new();
    if let Some(u) = v["utils"].as_object() {
        for (k, x) in u {
            utils.insert(k.clone(), Util { size: x["size"].as_u64().unwrap_or(0), url: s(&x["url"]), md5: s(&x["md5"]) });
        }
    }
    Some(Catalog { items, utils, fetched })
}

/// The catalog on the card (may be old; None if never downloaded).
pub fn load_cached() -> Option<Catalog> {
    let p = dir().join("ports.json");
    let data = std::fs::read_to_string(&p).ok()?;
    let t = std::fs::metadata(&p).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    parse(&data, t)
}

pub fn stale(c: &Option<Catalog>) -> bool {
    c.as_ref().is_none_or(|c| now_epoch() - c.fetched > MAX_AGE)
}

/// Download the catalog (blocking: run it on a thread).
pub fn fetch() -> Result<Catalog, String> {
    let r = agent().get(CATALOG_URL).call().map_err(|e| e.to_string())?;
    let mut data = String::new();
    r.into_reader().take(64 << 20).read_to_string(&mut data).map_err(|e| e.to_string())?;
    let c = parse(&data, now_epoch()).ok_or("catalog: bad format")?;
    let _ = std::fs::create_dir_all(dir());
    let _ = crate::util::write_atomic(&dir().join("ports.json"), data.as_bytes());
    Ok(c)
}

/// Where a screenshot is kept (small JPEG/PNG as downloaded).
pub fn shot_path(it: &Item) -> PathBuf {
    dir().join("img").join(format!("{}.qoi", it.id))
}

/// Fetch a screenshot (blocking). Ok(path) when it's there.
pub fn fetch_shot(it: &Item) -> Result<PathBuf, String> {
    let p = shot_path(it);
    if p.exists() {
        return Ok(p);
    }
    if it.screenshot.is_empty() {
        return Err("no screenshot".into());
    }
    let url = format!("{IMG_BASE}/{}/{}", it.id, it.screenshot);
    let r = agent().get(&url).call().map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    r.into_reader().take(8 << 20).read_to_end(&mut data).map_err(|e| e.to_string())?;
    // keep them small: 320 px wide is plenty for a card and the details page
    let img = image::load_from_memory(&data).map_err(|e| e.to_string())?;
    let img = if img.width() > 320 { img.resize(320, 320 * img.height() / img.width().max(1), image::imageops::FilterType::Triangle) } else { img };
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let tmp = p.with_extension("part");
    let rgba = img.to_rgba8();
    crate::gfx::Surface::from_rgba(&rgba, rgba.width() as i32, rgba.height() as i32).save_qoi(&tmp).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    Ok(p)
}

/// Is it installed? Any of its folders or scripts in the ports folder.
pub fn installed(it: &Item) -> bool {
    let ports = &paths().ports;
    it.items.iter().any(|x| !x.is_empty() && ports.join(x).exists())
}

/// Runtimes it needs that aren't on the card yet.
pub fn missing_runtimes(it: &Item) -> Vec<String> {
    it.runtime.iter().filter(|r| !crate::library::runtime_present(r)).cloned().collect()
}

pub type Prog = Arc<Mutex<(String, String, f32)>>;

/// Download one file into `to`, checking its MD5. Progress from `f0` to `f1`.
fn download(url: &str, md5: &str, size: u64, to: &Path, prog: &Prog, label: &str, f0: f32, f1: f32) -> Result<(), String> {
    let r = agent().get(url).call().map_err(|e| e.to_string())?;
    let total = r.header("Content-Length").and_then(|v| v.parse::<u64>().ok()).unwrap_or(size).max(1);
    let tmp = to.with_extension("part");
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut rd = r.into_reader();
    let mut buf = vec![0u8; 64 * 1024];
    let mut got = 0u64;
    let mut h = Md5::new();
    loop {
        let n = rd.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        h.update(&buf[..n]);
        got += n as u64;
        let mb = |b: u64| b as f32 / 1_048_576.0;
        *prog.lock().unwrap() = (label.to_string(), format!("{:.1} / {:.1} MB", mb(got), mb(total)), f0 + (f1 - f0) * (got as f32 / total as f32).min(1.0));
    }
    f.sync_all().ok();
    drop(f);
    if !md5.is_empty() && h.hex() != md5.to_lowercase() {
        let _ = std::fs::remove_file(&tmp);
        return Err("download damaged (MD5)".into());
    }
    std::fs::rename(&tmp, to).map_err(|e| e.to_string())
}

/// Download a port and the runtimes it lacks into the games folder, then
/// install everything waiting there. Runs on the install thread.
pub fn get(it: &Item, utils: &std::collections::HashMap<String, Util>, prog: &Prog) -> crate::installer::Report {
    let drop_dir = crate::folders::path(crate::folders::Folder::Ports);
    let _ = std::fs::create_dir_all(&drop_dir);
    let label = crate::t!("store.downloading").to_string();
    let mut files: Vec<(String, String, u64, String)> = vec![(it.url.clone(), it.md5.clone(), it.size, it.zip.clone())];
    for r in missing_runtimes(it) {
        if let Some(u) = utils.get(&r) {
            files.push((u.url.clone(), u.md5.clone(), u.size, r.clone()));
        }
    }
    let total: u64 = files.iter().map(|f| f.2.max(1)).sum::<u64>().max(1);
    let mut done = 0u64;
    for (url, md5, size, name) in &files {
        let f0 = 0.7 * done as f32 / total as f32;
        let f1 = 0.7 * (done + size.max(&1)) as f32 / total as f32;
        if let Err(e) = download(url, md5, *size, &drop_dir.join(name), prog, &format!("{label} {name}"), f0, f1) {
            crate::logln!("store: {name}: {e}");
            let mut rep = crate::installer::Report::default();
            rep.errors.push(format!("{name}: {e}"));
            return rep;
        }
        done += size.max(&1);
    }
    crate::logln!("store: downloaded {} ({} files)", it.title, files.len());
    crate::installer::install_all(&mut |stage, name, f| {
        *prog.lock().unwrap() = (stage.to_string(), name.to_string(), 0.7 + 0.3 * f);
    })
}

/// MD5 (to check downloads against the catalog).
pub struct Md5 {
    s: [u32; 4],
    buf: Vec<u8>,
    len: u64,
}

impl Md5 {
    pub fn new() -> Md5 {
        Md5 { s: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476], buf: Vec::with_capacity(64), len: 0 }
    }
    pub fn update(&mut self, mut d: &[u8]) {
        self.len += d.len() as u64;
        if !self.buf.is_empty() {
            let need = 64 - self.buf.len();
            let take = need.min(d.len());
            self.buf.extend_from_slice(&d[..take]);
            d = &d[take..];
            if self.buf.len() == 64 {
                let b: [u8; 64] = self.buf[..].try_into().unwrap();
                self.block(&b);
                self.buf.clear();
            }
        }
        while d.len() >= 64 {
            self.block(d[..64].try_into().unwrap());
            d = &d[64..];
        }
        self.buf.extend_from_slice(d);
    }
    fn block(&mut self, b: &[u8; 64]) {
        const S: [u32; 64] = [7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21];
        let k: [u32; 64] = std::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32);
        let m: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap()));
        let [mut a, mut bb, mut c, mut d] = self.s;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((bb & c) | (!bb & d), i),
                1 => ((d & bb) | (!d & c), (5 * i + 1) % 16),
                2 => (bb ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (bb | !d), (7 * i) % 16),
            };
            let t = d;
            d = c;
            c = bb;
            bb = bb.wrapping_add(a.wrapping_add(f).wrapping_add(k[i]).wrapping_add(m[g]).rotate_left(S[i]));
            a = t;
        }
        self.s = [self.s[0].wrapping_add(a), self.s[1].wrapping_add(bb), self.s[2].wrapping_add(c), self.s[3].wrapping_add(d)];
    }
    pub fn hex(mut self) -> String {
        let bits = self.len.wrapping_mul(8);
        let mut pad = vec![0x80u8];
        while (self.buf.len() + pad.len()) % 64 != 56 {
            pad.push(0);
        }
        pad.extend_from_slice(&bits.to_le_bytes());
        let len = self.len;
        self.update(&pad);
        self.len = len;
        self.s.iter().flat_map(|w| w.to_le_bytes()).map(|b| format!("{b:02x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn md5_known() {
        let mut h = Md5::new();
        h.update(b"The quick brown fox jumps over the lazy dog");
        assert_eq!(h.hex(), "9e107d9d372bb6826bd81d3542a419d6");
        let mut h = Md5::new();
        for _ in 0..1000 {
            h.update(b"abcdefghij");
        }
        let mut r = Md5::new();
        r.update(&b"abcdefghij".repeat(1000));
        assert_eq!(h.hex(), r.hex());
        assert_eq!(Md5::new().hex(), "d41d8cd98f00b204e9800998ecf8427e");
    }
}
