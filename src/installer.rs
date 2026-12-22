//! Port installer: everything dropped into /Porty is installed on boot.
//!  * PortMaster *.zip           -> extracted into the ports dir, zip removed
//!  * extracted "Game.sh + game/" (or a folder wrapping them) -> moved
//!  * a folder named like an installed game's folder -> merged into it
//!    (that's how the user adds game files for ports that need them)
//!  * *.squashfs                 -> PortMaster runtimes
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::folders::{self, Folder};
use crate::gfx::{alpha, rect, Surface};
use crate::theme::Theme;
use crate::util::{now_epoch, paths, read_string, sanitize_id, Kv};

/// Version of the prerendered images in meta/ (bumped when their format changes).
const IMG_VERSION: i64 = 2;

#[derive(Default, Debug)]
pub struct Report {
    pub installed: Vec<String>,
    pub merged: Vec<String>,
    pub runtimes: Vec<String>,
    pub walls: Vec<String>,
    pub migrated: usize,
    pub errors: Vec<String>,
    /// old games copied from .backup, and whether space ran out
    pub imported: usize,
    pub import_full: bool,
}
impl Report {
    pub fn summary(&self) -> String {
        let mut s = Vec::new();
        if self.imported > 0 {
            s.push(crate::i18n::plural("report.imported", self.imported as i64));
        } else if !self.installed.is_empty() {
            s.push(t!("report.installed", self.installed.join(", ")));
        }
        if self.import_full {
            s.push(t!("import.no_space").into());
        }
        if !self.merged.is_empty() {
            s.push(t!("report.merged", self.merged.join(", ")));
        }
        if !self.runtimes.is_empty() {
            s.push(t!("report.runtimes", self.runtimes.join(", ")));
        }
        if !self.walls.is_empty() {
            s.push(crate::i18n::plural("report.walls", self.walls.len() as i64));
        }
        if !self.errors.is_empty() {
            s.push(t!("report.errors", self.errors.join("; ")));
        }
        if s.is_empty() && self.migrated == 0 {
            t!("report.nothing").into()
        } else {
            s.join(" · ")
        }
    }
}

fn ignored(name: &str) -> bool {
    let l = name.to_lowercase();
    l.starts_with('.') || folders::is_readme(name) || l.starts_with("readme") || l == "desktop.ini" || l == "thumbs.db" || l.ends_with(".part") || l.ends_with(".crdownload")
}

/// Items waiting in the Ports folder.
pub fn pending() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(folders::path(Folder::Ports))
        .map(|rd| {
            rd.flatten()
                .filter(|e| !ignored(&e.file_name().to_string_lossy()))
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir() || {
                        let l = p.to_string_lossy().to_lowercase();
                        l.ends_with(".zip") || l.ends_with(".squashfs") || l.ends_with(".sh") || crate::emu::front::is_rom(p)
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Everything the installer would do on the next run (ports, wallpapers, old images).
pub fn pending_count() -> usize {
    pending().len() + crate::walls::pending().len() + needs_migration().len()
}

/// Games whose prerendered images are from an older version.
pub fn needs_migration() -> Vec<PathBuf> {
    fs::read_dir(&paths().meta)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    let info = Kv::load(&p.join("info.txt"));
                    !info.0.is_empty() && info.i("img", 0) < IMG_VERSION
                })
                .collect()
        })
        .unwrap_or_default()
}

pub type Progress<'a> = &'a mut dyn FnMut(&str, &str, f32);

pub fn install_all(cb: Progress) -> Report {
    let mut rep = Report::default();
    let items = pending();
    let walls = crate::walls::pending();
    let migrate = needs_migration();
    let n = (items.len() + walls.len() + migrate.len()).max(1) as f32;
    let _ = fs::create_dir_all(&paths().ports);
    for (i, item) in items.iter().enumerate() {
        let name = item.file_name().unwrap().to_string_lossy().to_string();
        let base = i as f32 / n;
        let mut sub = |stage: &str, what: &str, f: f32| cb(stage, what, base + f / n);
        let lower = name.to_lowercase();
        let r = if item.is_dir() {
            install_dir(item, &mut rep, &mut sub)
        } else if lower.ends_with(".zip") {
            install_zip(item, &mut rep, &mut sub)
        } else if crate::emu::front::is_rom(item) {
            sub(t!("install.rom"), &name, 0.2);
            install_rom(item).map(|t| rep.installed.push(t))
        } else if lower.ends_with(".squashfs") {
            let _ = fs::create_dir_all(&paths().pmlibs);
            move_replace(item, &paths().pmlibs.join(&name)).map(|_| rep.runtimes.push(name.trim_end_matches(".squashfs").to_string()))
        } else if lower.ends_with(".sh") {
            move_replace(item, &paths().ports.join(&name)).and_then(|_| {
                let t = make_meta(&paths().ports.join(&name))?;
                rep.installed.push(t);
                Ok(())
            })
        } else {
            Ok(())
        };
        if let Err(e) = r {
            crate::logln!("install {}: {}", name, e);
            rep.errors.push(format!("{name}: {e}"));
        }
    }
    let mut done = items.len();
    for w in &walls {
        let name = w.file_name().unwrap_or_default().to_string_lossy().to_string();
        cb(t!("install.wallpaper"), &name, done as f32 / n);
        match crate::walls::process(w) {
            Ok(id) => rep.walls.push(id),
            Err(e) => rep.errors.push(format!("{name}: {e}")),
        }
        done += 1;
    }
    crate::walls::cleanup();
    for m in &migrate {
        let info = Kv::load(&m.join("info.txt"));
        let sh = paths().ports.join(info.s("sh", ""));
        cb(t!("install.refreshing"), &info.s("title", ""), done as f32 / n);
        if sh.is_file() {
            let _ = make_meta(&sh);
        } else {
            let mut info = info;
            info.set("img", IMG_VERSION);
            let _ = info.save(&m.join("info.txt"));
        }
        rep.migrated += 1;
        done += 1;
    }
    cb(t!("install.done"), "", 1.0);
    crate::library::invalidate_index();
    crate::util::write_str(&paths().tmp.join("library.stamp"), &now_epoch().to_string());
    rep
}

fn move_replace(src: &Path, dst: &Path) -> std::io::Result<()> {
    if dst.exists() {
        if dst.is_dir() {
            fs::remove_dir_all(dst)?;
        } else {
            fs::remove_file(dst)?;
        }
    }
    fs::rename(src, dst).or_else(|_| {
        fs::copy(src, dst)?;
        fs::remove_file(src)
    })
}

/// Move `src` into `dst`, merging directories (instant renames on the same card).
fn merge_move(src: &Path, dst: &Path) -> std::io::Result<()> {
    if !dst.exists() {
        return fs::rename(src, dst);
    }
    if !dst.is_dir() || !src.is_dir() {
        return move_replace(src, dst);
    }
    for e in fs::read_dir(src)?.flatten() {
        let p = e.path();
        let d = dst.join(e.file_name());
        if p.is_dir() {
            merge_move(&p, &d)?;
        } else {
            move_replace(&p, &d)?;
        }
    }
    fs::remove_dir(src)
}

fn find_installed_dir(name: &str) -> Option<String> {
    let l = name.to_lowercase();
    fs::read_dir(&paths().ports).ok()?.flatten().find_map(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        (e.path().is_dir() && n.to_lowercase() == l).then_some(n)
    })
}

/// Place an extracted tree (Game.sh + game/ [+ ports/ prefix]) into the ports dir.
fn place_tree(root: &Path, rep: &mut Report) -> std::io::Result<()> {
    let mut scripts = Vec::new();
    let mut dirs = Vec::new();
    for e in fs::read_dir(root)?.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        let p = e.path();
        if p.is_dir() && n.eq_ignore_ascii_case("ports") {
            place_tree(&p, rep)?;
            continue;
        }
        if p.is_dir() {
            dirs.push((n, p));
        } else if n.to_lowercase().ends_with(".sh") {
            scripts.push((n, p));
        }
    }
    for (n, p) in dirs {
        let target = find_installed_dir(&n).unwrap_or(n);
        merge_move(&p, &paths().ports.join(target))?;
    }
    for (n, p) in scripts {
        let dst = paths().ports.join(&n);
        move_replace(&p, &dst)?;
        fix_script(&dst);
        match make_meta(&dst) {
            Ok(t) => rep.installed.push(t),
            Err(e) => rep.errors.push(format!("{n}: {e}")),
        }
    }
    Ok(())
}

/// CRLF -> LF (scripts edited on Windows break bash).
fn fix_script(p: &Path) {
    if let Ok(b) = fs::read(p) {
        if b.windows(2).any(|w| w == b"\r\n") {
            let s: Vec<u8> = b.into_iter().filter(|&c| c != b'\r').collect();
            let _ = fs::write(p, s);
        }
    }
}

fn install_dir(item: &Path, rep: &mut Report, cb: &mut dyn FnMut(&str, &str, f32)) -> std::io::Result<()> {
    let name = item.file_name().unwrap().to_string_lossy().to_string();
    cb(t!("install.moving"), &name, 0.2);
    // 1) game files for an installed port
    if let Some(existing) = find_installed_dir(&name) {
        let has_sh = fs::read_dir(item)?.flatten().any(|e| e.file_name().to_string_lossy().to_lowercase().ends_with(".sh"));
        if !has_sh {
            merge_move(item, &paths().ports.join(&existing))?;
            mark_data_added(&existing);
            // an icon.png dropped in with the files: re-render the images
            if paths().ports.join(&existing).join("icon.png").is_file() {
                refresh_meta_for_dir(&existing);
            }
            rep.merged.push(existing);
            return Ok(());
        }
    }
    // 2) wrapper with scripts inside / "ports" folder
    let has_sh = fs::read_dir(item)?.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_lowercase();
        n.ends_with(".sh") || (n == "ports" && e.path().is_dir())
    });
    if has_sh {
        place_tree(item, rep)?;
        let _ = fs::remove_dir_all(item);
        return Ok(());
    }
    // 3) a bare game folder whose script is already installed or comes later
    if item.join("port.json").exists() {
        merge_move(item, &paths().ports.join(&name))?;
        return Ok(());
    }
    Err(std::io::Error::other(t!("install.unknown_folder")))
}

fn refresh_meta_for_dir(dir: &str) {
    if let Ok(rd) = fs::read_dir(&paths().meta) {
        for e in rd.flatten() {
            let info = Kv::load(&e.path().join("info.txt"));
            if info.s("dir", "").eq_ignore_ascii_case(dir) {
                let _ = make_meta(&paths().ports.join(info.s("sh", "")));
            }
        }
    }
}

fn mark_data_added(dir: &str) {
    if let Ok(rd) = fs::read_dir(&paths().meta) {
        for e in rd.flatten() {
            let info = Kv::load(&e.path().join("info.txt"));
            if info.s("dir", "").eq_ignore_ascii_case(dir) {
                let mut st = Kv::load(&e.path().join("state.txt"));
                st.set("data_added", 1);
                let _ = st.save(&e.path().join("state.txt"));
            }
        }
    }
}

fn install_zip(item: &Path, rep: &mut Report, cb: &mut dyn FnMut(&str, &str, f32)) -> std::io::Result<()> {
    let name = item.file_name().unwrap().to_string_lossy().to_string();
    let f = fs::File::open(item)?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| std::io::Error::other(format!("{} ({e})", t!("install.bad_zip"))))?;
    let staging = paths().ports.join(".staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)?;
    let total: u64 = (0..zip.len()).filter_map(|i| zip.by_index_raw(i).ok().map(|f| f.size())).sum::<u64>().max(1);
    let mut done = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    for i in 0..zip.len() {
        let mut zf = zip.by_index(i).map_err(|e| std::io::Error::other(e.to_string()))?;
        let Some(rel) = zf.enclosed_name() else { continue };
        let out = staging.join(&rel);
        if zf.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        if zf.is_symlink() {
            continue; // FAT32 has no symlinks
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut o = fs::File::create(&out)?;
        loop {
            let n = zf.read(&mut buf)?;
            if n == 0 {
                break;
            }
            o.write_all(&buf[..n])?;
            done += n as u64;
            cb(t!("install.unpacking"), &name, 0.9 * done as f32 / total as f32);
        }
    }
    cb(t!("install.installing"), &name, 0.92);
    place_tree(&staging, rep)?;
    let _ = fs::remove_dir_all(&staging);
    fs::remove_file(item)?;
    Ok(())
}

// ------------------------------------------------------------------ metadata

pub(crate) fn gamedir_from_script(sh: &Path) -> Option<String> {
    let s = read_string(sh)?;
    for line in s.lines() {
        let l = line.trim();
        if let Some(v) = l.strip_prefix("GAMEDIR=").or_else(|| l.strip_prefix("export GAMEDIR=")) {
            let v = v.trim_matches(|c| c == '"' || c == '\'');
            if let Some(i) = v.find("ports/") {
                let rest = &v[i + 6..];
                let d = rest.split('/').next().unwrap_or("").trim_matches('"');
                if !d.is_empty() && !d.contains('$') {
                    return Some(d.to_string());
                }
            }
        }
    }
    None
}

fn jstr(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(a) => a.iter().map(jstr).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

/// Create/refresh .leafyui/data/meta/<id>/ for a port script. Returns the title.
pub fn make_meta(sh: &Path) -> std::io::Result<String> {
    let file = sh.file_name().unwrap().to_string_lossy().to_string();
    let stem = file.trim_end_matches(".sh").trim_end_matches(".SH").to_string();
    let id = sanitize_id(&stem);
    let ports = &paths().ports;
    let mut dir = gamedir_from_script(sh).unwrap_or_default();
    if dir.is_empty() || !ports.join(&dir).is_dir() {
        if let Some(d) = find_installed_dir(&stem).or_else(|| find_installed_dir(&id)) {
            dir = d;
        }
    }
    if let Some(d) = find_installed_dir(&dir) {
        dir = d;
    }
    let gdir = ports.join(&dir);
    let mut title = stem.replace(['_', '.'], " ");
    let (mut desc, mut genres, mut porter, mut runtime) = (String::new(), String::new(), String::new(), String::new());
    let mut rtr = true;
    let mut images: Vec<String> = Vec::new();
    if !dir.is_empty() {
        if let Some(js) = read_string(&gdir.join("port.json")).and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()) {
            let a = &js["attr"];
            if let Some(t) = a["title"].as_str().filter(|t| !t.is_empty()) {
                title = t.to_string();
            }
            desc = jstr(&a["desc"]);
            genres = jstr(&a["genres"]);
            porter = jstr(&a["porter"]);
            runtime = jstr(&a["runtime"]);
            rtr = a["rtr"].as_bool().unwrap_or(true);
            if let Some(o) = a["image"].as_object() {
                for k in ["cover", "screenshot"] {
                    if let Some(v) = o.get(k).and_then(|v| v.as_str()) {
                        images.push(v.to_string());
                    }
                }
            }
        }
    }
    for c in ["cover.png", "cover.jpg", "screenshot.png", "screenshot.jpg", "splash.png", "splash.jpg"] {
        images.push(c.to_string());
    }
    let meta = paths().meta.join(&id);
    fs::create_dir_all(&meta)?;
    let mut info = Kv::load(&meta.join("info.txt"));
    let added = info.i("added", now_epoch());
    info.set("title", &title);
    info.set("sh", &file);
    info.set("dir", &dir);
    info.set("desc", &desc);
    info.set("genres", &genres);
    info.set("porter", &porter);
    info.set("runtime", &runtime);
    info.set("rtr", rtr as i32);
    info.set("added", added);
    info.set("img", IMG_VERSION);
    info.save(&meta.join("info.txt"))?;
    if !meta.join("state.txt").exists() {
        let mut st = Kv::default();
        st.set("last", 0);
        let _ = st.save(&meta.join("state.txt"));
    }
    if !dir.is_empty() {
        let icon = ["icon.png", "icon.jpg"].iter().map(|n| gdir.join(n)).find(|p| p.is_file());
        let mut done = false;
        for im in &images {
            let p = gdir.join(im);
            if p.is_file() && make_images(&meta, &p, icon.as_deref()).is_ok() {
                done = true;
                break;
            }
        }
        if !done {
            if let Some(ic) = &icon {
                let _ = make_images(&meta, ic, None);
            }
        }
    }
    Ok(title)
}

/// Shading behind the home screen's text, shaped for the layout and in the
/// theme's own color (dark scrim on dark themes, light veil on light ones).
/// Composed at run time over wallpapers and game art; never baked into files.
/// Shade over the wallpaper where text sits. `shadow` off keeps only what the
/// status bar and the row need to read.
pub fn home_scrim(bg: &mut Surface, th: &Theme, layout: &str, shadow: bool) {
    let (w, h) = (crate::W, crate::H);
    let c = if th.dark { 0xFF000000 } else { th.surface };
    let k = if th.dark { 1.0 } else { 1.12 };
    let a = |v: i32| alpha(c, ((v as f32 * k) as i32).min(255));
    if layout == "row_bottom" && shadow {
        // one shade from the very top (under the status bar too), no seam
        bg.vgradient(rect(0, 0, w, 100), a(0xB0), a(0xA8));
        bg.fill(rect(0, 100, w, 70), a(0xA8));
        bg.vgradient(rect(0, 170, w, 110), a(0xA8), a(0));
        bg.vgradient(rect(0, 380, w, h - 380), a(0), a(0x90));
        bg.hgradient(rect(0, 0, 470, h), a(0x40), a(0));
        return;
    }
    bg.vgradient(rect(0, 0, w, 64), a(0x90), a(0));
    if !shadow && (layout == "row" || layout == "row_bottom") {
        return;
    }
    match layout {
        "grid" | "bubbles" => {
            bg.fill(rect(0, 0, w, h), a(0x50));
            bg.vgradient(rect(0, 300, w, 70), a(0), a(0xB0));
            bg.fill(rect(0, 370, w, h - 370), a(0xB0));
        }
        "list" => {
            bg.fill(rect(0, 0, w, h), a(0x80));
            bg.hgradient(rect(330, 0, w - 330, h), a(0x10), a(0x50));
        }
        _ => {
            bg.vgradient(rect(0, 150, w, 170), a(0), a(0xC8));
            bg.fill(rect(0, 320, w, h - 320), a(0xC8));
            bg.hgradient(rect(0, 0, 470, h), a(0x48), a(0));
        }
    }
}

/// Square crop that keeps the busiest part of a wide (or tall) picture:
/// screenshots rarely have their subject in the exact center.
pub fn smart_square(src: &Surface) -> Surface {
    let (w, h) = (src.w, src.h);
    if (w - h).abs() <= w.min(h) / 20 {
        return src.cover(w.min(h), w.min(h));
    }
    // detail map on a small copy: luminance gradients + a bit of saturation
    let sw = 96;
    let sh = (h * sw / w).max(1);
    let (sw, sh) = if w >= h { (sw, sh) } else { ((w * 96 / h).max(1), 96) };
    let small = src.scaled(sw, sh);
    let lum = |p: u32| ((p >> 16 & 255) * 3 + (p >> 8 & 255) * 6 + (p & 255)) as i32 / 10;
    let sat = |p: u32| {
        let (r, g, b) = ((p >> 16 & 255) as i32, (p >> 8 & 255) as i32, (p & 255) as i32);
        r.max(g).max(b) - r.min(g).min(b)
    };
    let horizontal = w >= h;
    let n = if horizontal { sw } else { sh };
    let mut col = vec![0i64; n as usize];
    for y in 1..sh - 1 {
        for x in 1..sw - 1 {
            let p = small.px[(y * sw + x) as usize];
            let gx = (lum(small.px[(y * sw + x + 1) as usize]) - lum(small.px[(y * sw + x - 1) as usize])).abs();
            let gy = (lum(small.px[((y + 1) * sw + x) as usize]) - lum(small.px[((y - 1) * sw + x) as usize])).abs();
            let e = (gx + gy) as i64 + sat(p) as i64 / 3;
            col[if horizontal { x } else { y } as usize] += e;
        }
    }
    let win = if horizontal { sh } else { sw };
    let mut best = (i64::MIN, 0);
    let center = (n - win) / 2;
    let mut sum: i64 = col.iter().take(win as usize).sum();
    for start in 0..=(n - win) {
        if start > 0 {
            sum += col[(start + win - 1) as usize] - col[(start - 1) as usize];
        }
        // gentle pull toward the middle so flat pictures still crop centered
        let score = sum - (start - center).abs() as i64 * sum / (n as i64 * 3).max(1);
        if score > best.0 {
            best = (score, start);
        }
    }
    let side = w.min(h);
    let off = (best.1 as i64 * if horizontal { w } else { h } as i64 / n as i64) as i32;
    let off = off.clamp(0, (w.max(h) - side).max(0));
    let mut out = Surface::new(side, side);
    let (sx, sy) = if horizontal { (off, 0) } else { (0, off) };
    out.blit_rr(src, rect(0, 0, side, side), sx, sy, [0.0; 4], 255);
    out
}

fn load_image(p: &Path) -> Result<Surface, String> {
    let im = image::open(p).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = (im.width() as i32, im.height() as i32);
    if w < 16 || h < 16 {
        return Err(t!("install.image_small").into());
    }
    Ok(Surface::from_rgba(im.as_raw(), w, h))
}

/// Prerender: icons at the drawn sizes (from icon.png when the game has one,
/// else a smart square crop of its art), full-screen background, blurred copy.
pub fn make_images(meta: &Path, img: &Path, icon: Option<&Path>) -> Result<(), String> {
    let src = load_image(img)?;
    let icon_src = match icon.map(load_image) {
        Some(Ok(s)) => s.cover(s.w.min(s.h), s.w.min(s.h)),
        _ => smart_square(&src),
    };
    make_icons(meta, &icon_src)?;
    let mut bg = src.cover(crate::W, crate::H);
    for p in bg.px.iter_mut() {
        *p |= 0xFF000000;
    }
    bg.save_qoi(&meta.join("bg.qoi")).map_err(|e| e.to_string())?;
    let blur = bg.blur(60);
    blur.save_qoi(&meta.join("bgblur.qoi")).map_err(|e| e.to_string())?;
    Ok(())
}

/// Icons only, at every drawn size, from a square picture.
fn make_icons(meta: &Path, icon_src: &Surface) -> Result<(), String> {
    // icons at the exact sizes the UI draws, continuous corners baked into alpha:
    // drawing them is a plain alpha blit, no scaling or masking per frame
    let master = icon_src.scaled(crate::library::ICON_BIG * 2, crate::library::ICON_BIG * 2);
    for size in [crate::library::ICON_BIG, crate::library::ICON_SMALL, crate::library::ICON_SHEET] {
        let sq = master.scaled(size, size);
        let mut icon = Surface::new(size, size);
        icon.blit_rr(&sq, rect(0, 0, size, size), 0, 0, crate::gfx::radii(crate::widgets::icon_radius(size)), 255);
        icon.save_qoi(&meta.join(format!("icon_{size}.qoi"))).map_err(|e| e.to_string())?;
    }
    let _ = fs::remove_file(meta.join("icon.qoi"));
    Ok(())
}

/// `leafyui install` — console entry for the boot script.
pub fn cli() -> i32 {
    let mut last = String::new();
    let rep = install_all(&mut |stage, name, f| {
        let line = format!("{stage} {name} {:.0}%", (f * 10.0).floor() * 10.0);
        if line != last {
            crate::logln!("{line}");
            last = line;
        }
    });
    println!("{}", rep.summary());
    if rep.errors.is_empty() {
        0
    } else {
        1
    }
}

/// A ROM dropped into the games folder becomes a game like any port: its own
/// folder (the ROM and a picture of its title screen), a launch script that
/// runs LeafyUI's emulator, and the usual metadata.
fn install_rom(rom: &Path) -> std::io::Result<String> {
    let file = rom.file_name().unwrap().to_string_lossy().to_string();
    let stem = rom.file_stem().unwrap().to_string_lossy().to_string();
    let title = clean_rom_title(&stem);
    let ports = &paths().ports;
    let mut id = sanitize_id(&title);
    // never land in a port's folder of the same name
    if ports.join(&id).is_dir() && !ports.join(&id).join(&file).exists() && !ports.join(&id).join(".rom").exists() {
        id = format!("{id}_rom");
    }
    let dir = ports.join(&id);
    fs::create_dir_all(&dir)?;
    move_replace(rom, &dir.join(&file))?;
    fs::write(dir.join(".rom"), &file)?;
    let system = crate::emu::front::system_name(&dir.join(&file));
    let th = crate::theme::current(&crate::theme::settings());
    if let Some(pic) = crate::emu::front::thumbnail(&dir.join(&file), &th) {
        let mut rgba = Vec::with_capacity(pic.px.len() * 4);
        for p in &pic.px {
            rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
        }
        let _ = image::save_buffer(dir.join("cover.png"), &rgba, pic.w as u32, pic.h as u32, image::ColorType::Rgba8);
    }
    let js = serde_json::json!({"attr": {"title": title, "desc": "", "genres": [system], "porter": "LeafyUI", "runtime": "", "rtr": true, "image": {"cover": "cover.png"}}});
    fs::write(dir.join("port.json"), js.to_string())?;
    let sh = ports.join(format!("{id}.sh"));
    let bin = paths().sys.join("bin/leafyui");
    let script = format!("#!/bin/sh\n# {system}, on LeafyUI's own emulator\nGAMEDIR=\"{}\"\nexec \"{}\" play \"$GAMEDIR/{}\"\n", dir.display(), bin.display(), file);
    fs::write(&sh, script)?;
    let t = make_meta(&sh)?;
    // light games: the battery-saving CPU profile is plenty
    let st_path = paths().meta.join(sanitize_id(&id)).join("state.txt");
    let mut st = Kv::load(&st_path);
    if st.s("cpu", "").is_empty() {
        st.set("cpu", "save");
        let _ = st.save(&st_path);
    }
    Ok(t)
}

/// "Tetris (World) (Rev 1) [!]" -> "Tetris"
fn clean_rom_title(stem: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in stem.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1i32).max(0),
            _ if depth == 0 => out.push(if c == '_' { ' ' } else { c }),
            _ => {}
        }
    }
    let t = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        stem.to_string()
    } else {
        t
    }
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Own icons: a picture in the Icons folder named like a game (its title,
/// file or folder name; case, spaces and signs don't matter) replaces that
/// game's icon. Taking the picture away brings the original back. Checked at
/// every start: one folder listing, work only when something changed.
pub fn custom_icons(games: &[crate::library::Game]) -> bool {
    let dir = folders::path(Folder::Icons);
    let mut pics: Vec<(String, PathBuf, i64)> = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase()).unwrap_or_default();
            if matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
                let m = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
                pics.push((norm(&p.file_stem().unwrap_or_default().to_string_lossy()), p, m));
            }
        }
    }
    let mut changed = false;
    for g in games {
        let keys = [norm(&g.title), norm(&g.id), norm(g.sh.trim_end_matches(".sh")), norm(&g.dir)];
        let pic = pics.iter().find(|(k, _, _)| !k.is_empty() && keys.contains(k));
        let mark = g.meta_dir().join("custom_icon.txt");
        let had = read_string(&mark).unwrap_or_default();
        match pic {
            Some((_, p, m)) => {
                let want = format!("{}:{m}", p.file_name().unwrap_or_default().to_string_lossy());
                if had.trim() != want {
                    match load_image(p).and_then(|s| make_icons(&g.meta_dir(), &s.cover(s.w.min(s.h), s.w.min(s.h)))) {
                        Ok(()) => {
                            crate::util::write_str(&mark, &want);
                            crate::logln!("icons: {} <- {}", g.title, p.display());
                            changed = true;
                        }
                        Err(e) => crate::logln!("icons: {}: {e}", p.display()),
                    }
                }
            }
            None if !had.is_empty() => {
                let _ = fs::remove_file(&mark);
                let _ = make_meta(&g.sh_path());
                crate::logln!("icons: {} back to its own icon", g.title);
                changed = true;
            }
            None => {}
        }
    }
    changed
}
