//! Games from the old system kept in `.backup` (NextUI layout: scripts in
//! `Roms/Ports (Ports)`, game folders in `Roms/PM`). They are copied into the
//! games folder and then installed like anything dropped there. The backup is
//! only read, never changed. Started only by the user (Settings > Games).
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::folders::{self, Folder};
use crate::util::paths;

pub struct Found {
    pub sh: PathBuf,
    /// None: the game's folder is already there (installed, or brought by
    /// another script of the same game), only the script is copied
    pub dir: Option<PathBuf>,
    pub gamedir: String,
}

fn backup() -> PathBuf {
    paths().root.join(".backup")
}

const TMP: &str = ".leafyui-import";

/// Old games not installed yet (a few hundred stats; called when Games settings open).
pub fn find() -> Vec<Found> {
    let roms = backup().join("Roms");
    let Ok(rd) = fs::read_dir(&roms) else { return Vec::new() };
    let dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    let script_dirs: Vec<&PathBuf> = dirs.iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("ports"))).collect();
    let games = folders::path(Folder::Ports);
    let mut out: Vec<Found> = Vec::new();
    for sd in script_dirs {
        let Ok(rd) = fs::read_dir(sd) else { continue };
        let mut shs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("sh"))).collect();
        shs.sort();
        for sh in shs {
            let Some(gd) = crate::installer::gamedir_from_script(&sh) else { continue };
            let name = sh.file_name().unwrap_or_default();
            if paths().ports.join(name).exists() || games.join(name).exists() {
                continue;
            }
            let have = paths().ports.join(&gd).is_dir() || games.join(&gd).is_dir() || out.iter().any(|f| f.gamedir == gd && f.dir.is_some());
            if have {
                out.push(Found { sh, dir: None, gamedir: gd });
                continue;
            }
            let cand = [roms.join("PM").join(&gd), sd.join(&gd), roms.join("PORTS").join(&gd)];
            if let Some(dir) = cand.into_iter().find(|d| d.is_dir()) {
                out.push(Found { sh, dir: Some(dir), gamedir: gd });
            }
        }
    }
    out
}

/// Free space on the card, in bytes.
pub fn free_bytes() -> u64 {
    let Ok(c) = std::ffi::CString::new(paths().root.to_string_lossy().as_bytes()) else { return 0 };
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut s) != 0 {
            return 0;
        }
        s.f_bavail as u64 * s.f_frsize as u64
    }
}

fn dir_size(p: &Path) -> u64 {
    let mut n = 0;
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => n += dir_size(&e.path()),
                Ok(_) => n += e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    n
}

fn copy_file(from: &Path, to: &Path, buf: &mut [u8]) -> std::io::Result<()> {
    let mut r = fs::File::open(from)?;
    let mut w = fs::File::create(to)?;
    loop {
        let n = r.read(buf)?;
        if n == 0 {
            break;
        }
        w.write_all(&buf[..n])?;
    }
    w.sync_all()
}

fn copy_tree(from: &Path, to: &Path, buf: &mut [u8]) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type()?.is_dir() {
            copy_tree(&src, &dst, buf)?;
        } else {
            copy_file(&src, &dst, buf)?;
        }
    }
    Ok(())
}

pub struct Outcome {
    pub copied: usize,
    pub no_space: bool,
    pub errors: Vec<String>,
}

/// Copy every game found into the games folder, one by one through a hidden
/// folder (an interrupted copy never looks like a finished game).
pub fn copy_all(cb: &mut dyn FnMut(&str, &str, f32)) -> Outcome {
    let found = find();
    let games = folders::path(Folder::Ports);
    let tmp = games.join(TMP);
    let _ = fs::remove_dir_all(&tmp);
    let mut out = Outcome { copied: 0, no_space: false, errors: Vec::new() };
    let mut buf = vec![0u8; 1 << 20];
    let n = found.len().max(1);
    for (i, f) in found.iter().enumerate() {
        let title = f.sh.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        cb(crate::t!("import.copying"), &title, i as f32 / n as f32);
        // keep half a gigabyte free for saves and the system
        let need = f.dir.as_deref().map(dir_size).unwrap_or(0) + 512 * 1024 * 1024;
        if need > free_bytes() {
            out.no_space = true;
            break;
        }
        let part = tmp.join(&f.gamedir);
        let sh_name = f.sh.file_name().unwrap_or_default().to_owned();
        let res = (|| -> std::io::Result<()> {
            fs::create_dir_all(&tmp)?;
            if let Some(d) = &f.dir {
                copy_tree(d, &part, &mut buf)?;
            }
            copy_file(&f.sh, &tmp.join(&sh_name), &mut buf)?;
            if f.dir.is_some() {
                fs::rename(&part, games.join(&f.gamedir))?;
            }
            fs::rename(tmp.join(&sh_name), games.join(&sh_name))
        })();
        match res {
            Ok(()) => out.copied += 1,
            Err(e) => {
                let _ = fs::remove_dir_all(&part);
                out.errors.push(format!("{title}: {e}"));
            }
        }
    }
    let _ = fs::remove_dir_all(&tmp);
    out
}
