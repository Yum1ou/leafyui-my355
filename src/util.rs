//! Paths, small file helpers, key=value files, logging.
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub struct Paths {
    pub root: PathBuf,   // /mnt/SDCARD
    pub sys: PathBuf,    // .leafyui
    pub res: PathBuf,    // .leafyui/res
    pub ports: PathBuf,  // .leafyui/data/ports   (PortMaster "ports" dir)
    pub meta: PathBuf,   // .leafyui/data/meta    (per-game metadata)
    pub cfg: PathBuf,    // .leafyui/config
    pub pmlibs: PathBuf, // PortMaster runtimes (*.squashfs)
    pub pmrt: PathBuf,   // PortMaster runtimes (folders, e.g. love_11.5)
    pub tmp: PathBuf,    // /tmp/leafyui
    pub logs: PathBuf,
    pub host: bool,
}

static PATHS: OnceLock<Paths> = OnceLock::new();

pub fn init_paths(root: &str, host: bool) {
    let root = PathBuf::from(root);
    let sys = root.join(".leafyui");
    let pm = sys.join("home/.local/share/PortMaster");
    let tmp = if host { PathBuf::from("/tmp/leafyui-host") } else { PathBuf::from("/tmp/leafyui") };
    let _ = fs::create_dir_all(&tmp);
    let p = Paths {
        res: sys.join("res"),
        ports: sys.join("data/ports"),
        meta: sys.join("data/meta"),
        cfg: sys.join("config"),
        pmlibs: pm.join("libs"),
        pmrt: pm.join("runtimes"),
        logs: sys.join("logs"),
        tmp,
        sys,
        root,
        host,
    };
    let _ = PATHS.set(p);
}

pub fn paths() -> &'static Paths {
    PATHS.get().expect("paths not initialised")
}

pub fn now_epoch() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

static START: OnceLock<Instant> = OnceLock::new();
pub fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn log(msg: &str) {
    let t = now_epoch();
    let (h, m, s) = ((t / 3600) % 24, (t / 60) % 60, t % 60);
    eprintln!("[{:02}:{:02}:{:02}] {}", h, m, s, msg);
}

#[macro_export]
macro_rules! logln {
    ($($t:tt)*) => { $crate::util::log(&format!($($t)*)) };
}

pub fn read_string(p: &Path) -> Option<String> {
    fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

pub fn read_int(p: &Path, def: i64) -> i64 {
    read_string(p).and_then(|s| s.trim().parse().ok()).unwrap_or(def)
}

pub fn write_atomic(p: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        let _ = fs::create_dir_all(d);
    }
    let tmp = p.with_extension("tmp~");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        let _ = f.sync_all();
    }
    fs::rename(&tmp, p)
}

pub fn write_str(p: &Path, s: &str) {
    let _ = fs::write(p, s);
}

pub fn dir_size(p: &Path) -> u64 {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::read_dir(p)
            .map(|rd| rd.flatten().map(|e| dir_size(&e.path())).sum())
            .unwrap_or(0),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

/// Simple ordered key=value store (UTF-8, one pair per line).
#[derive(Default, Clone)]
pub struct Kv(pub BTreeMap<String, String>);

impl Kv {
    pub fn load(p: &Path) -> Kv {
        let mut kv = Kv::default();
        if let Some(s) = read_string(p) {
            for line in s.lines() {
                if line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    kv.0.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
        kv
    }
    pub fn save(&self, p: &Path) -> std::io::Result<()> {
        let mut s = String::new();
        for (k, v) in &self.0 {
            s.push_str(k);
            s.push('=');
            s.push_str(&v.replace('\n', " "));
            s.push('\n');
        }
        write_atomic(p, s.as_bytes())
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.0.get(k).map(|s| s.as_str())
    }
    pub fn s(&self, k: &str, d: &str) -> String {
        self.get(k).unwrap_or(d).to_string()
    }
    pub fn i(&self, k: &str, d: i64) -> i64 {
        self.get(k).and_then(|v| v.parse().ok()).unwrap_or(d)
    }
    pub fn set(&mut self, k: &str, v: impl ToString) {
        self.0.insert(k.to_string(), v.to_string());
    }
}

/// Keep only safe ASCII chars for ids.
pub fn sanitize_id(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            o.push(c);
        } else if c == ' ' || c == '.' {
            o.push('_');
        }
    }
    if o.is_empty() {
        o.push_str("gra");
    }
    o
}

pub fn fmt_size(b: u64) -> String {
    let mb = b as f64 / 1048576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{:.0} MB", mb.max(1.0))
    }
}
