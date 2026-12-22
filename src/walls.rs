//! Wallpapers: any .png/.jpg dropped into the Wallpapers folder on the card.
//! Each one is processed once (on boot, by the installer) into a cache:
//! 640x480 QOI, picker thumbnail, Material seed color, blurred copies on demand.
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::folders::{self, Folder};
use crate::gfx::Surface;
use crate::util::{paths, sanitize_id, Kv};

#[derive(Clone, Debug)]
pub struct Wall {
    pub id: String,
    pub name: String,
    pub seed: u32,
    pub src: String, // file name in the folder
}

pub const THUMB_W: i32 = 176;
pub const THUMB_H: i32 = 132;

static LIST: RwLock<Option<Vec<Wall>>> = RwLock::new(None);

fn cache_root() -> PathBuf {
    paths().sys.join("data/walls")
}
pub fn cache_dir(id: &str) -> PathBuf {
    cache_root().join(id)
}
pub fn wall_path(id: &str) -> PathBuf {
    cache_dir(id).join("wall.qoi")
}
pub fn thumb_path(id: &str) -> PathBuf {
    cache_dir(id).join("thumb.qoi")
}

fn is_image(p: &Path) -> bool {
    let l = p.to_string_lossy().to_lowercase();
    l.ends_with(".png") || l.ends_with(".jpg") || l.ends_with(".jpeg")
}

fn sources() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(folders::path(Folder::Wallpapers))
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_image(p)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn id_of(src: &Path) -> String {
    sanitize_id(&src.file_stem().unwrap_or_default().to_string_lossy())
}

/// Size + a hash of the file's head and tail. Not the modification time: FAT
/// keeps it in local time with 2 s steps, so copying from a PC would make every
/// picture look changed on the console.
fn stamp(src: &Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    const CHUNK: u64 = 16 * 1024;
    let Ok(mut f) = std::fs::File::open(src) else { return String::new() };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut buf = vec![0u8; CHUNK as usize];
    let mut h: u64 = 0xcbf29ce484222325;
    let mut eat = |b: &[u8]| {
        for &x in b {
            h = (h ^ x as u64).wrapping_mul(0x100000001b3);
        }
    };
    let n = f.read(&mut buf).unwrap_or(0);
    eat(&buf[..n]);
    if size > CHUNK * 2 && f.seek(SeekFrom::End(-(CHUNK as i64))).is_ok() {
        let n = f.read(&mut buf).unwrap_or(0);
        eat(&buf[..n]);
    }
    format!("{size}:{h:016x}")
}

fn pretty(stem: &str) -> String {
    let s = stem.replace(['_', '-'], " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// Images that are new or changed since they were processed (or still in the
/// old cache format, which kept a full-screen copy next to the original).
pub fn pending() -> Vec<PathBuf> {
    sources()
        .into_iter()
        .filter(|src| {
            let id = id_of(src);
            let kv = Kv::load(&cache_dir(&id).join("info.txt"));
            kv.get("stamp") != Some(stamp(src).as_str()) || !thumb_path(&id).exists() || wall_path(&id).exists()
        })
        .collect()
}

/// Smallest size that still covers the screen (aspect kept, nothing cropped).
fn fit_size(w: u32, h: u32) -> (u32, u32) {
    let s = (crate::W as f32 / w as f32).max(crate::H as f32 / h as f32);
    if s >= 1.0 {
        (w, h)
    } else {
        (((w as f32 * s).ceil() as u32).max(crate::W as u32), ((h as f32 * s).ceil() as u32).max(crate::H as u32))
    }
}

fn encode_jpeg(im: &image::RgbaImage) -> Option<Vec<u8>> {
    let rgb = image::DynamicImage::ImageRgba8(im.clone()).to_rgb8(); // JPEG has no alpha
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8).ok()?;
    Some(out)
}

/// Make the picture on the card no bigger than it needs to be: scaled down to
/// just cover the screen and saved as a good JPEG (q90), but only when that
/// beats the original. Returns the (maybe renamed) file.
fn shrink(src: &Path, im: &image::RgbaImage) -> (PathBuf, Option<image::RgbaImage>) {
    let old_len = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    let (w, h) = (im.width(), im.height());
    let (nw, nh) = fit_size(w, h);
    if (nw, nh) == (w, h) && old_len < 100 * 1024 {
        return (src.to_path_buf(), None);
    }
    let small = if (nw, nh) != (w, h) { image::imageops::resize(im, nw, nh, image::imageops::FilterType::Triangle) } else { im.clone() };
    let Some(data) = encode_jpeg(&small) else { return (src.to_path_buf(), Some(small)) };
    let ext = "jpg";
    if data.len() as u64 * 10 >= old_len * 9 {
        return (src.to_path_buf(), Some(small));
    }
    let dst = src.with_extension(ext);
    if dst != src && dst.exists() {
        return (src.to_path_buf(), Some(small)); // "x.png" and "x.jpg" both there: leave them be
    }
    let tmp = src.with_extension(format!("{ext}.part"));
    if std::fs::write(&tmp, &data).is_err() || std::fs::rename(&tmp, &dst).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return (src.to_path_buf(), Some(small));
    }
    if dst != src {
        let _ = std::fs::remove_file(src);
    }
    crate::logln!("wallpaper {}: {} KB -> {} KB ({w}x{h} -> {nw}x{nh})", dst.display(), old_len / 1024, data.len() / 1024);
    (dst, Some(small))
}

/// Shrink the picture, then thumbnail + seed color. ~0.2-2 s per photo on the
/// console, once.
pub fn process(src: &Path) -> Result<String, String> {
    let im = image::open(src).map_err(|e| e.to_string())?.to_rgba8();
    if im.width() < 32 || im.height() < 32 {
        return Err("image too small".into());
    }
    let (src, small) = shrink(src, &im);
    let im = small.unwrap_or(im);
    let full = Surface::from_rgba(im.as_raw(), im.width() as i32, im.height() as i32);
    drop(im);
    let mut wall = full.cover(crate::W, crate::H);
    for p in wall.px.iter_mut() {
        *p |= 0xFF000000;
    }
    let id = id_of(&src);
    let dir = cache_dir(&id);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    wall.scaled(THUMB_W, THUMB_H).save_qoi(&dir.join("thumb.qoi")).map_err(|e| e.to_string())?;
    let seed = seed_of(&wall);
    let mut kv = Kv::default();
    let stem = src.file_stem().unwrap_or_default().to_string_lossy().to_string();
    kv.set("name", pretty(&stem));
    kv.set("seed", format!("{:06X}", seed & 0xFFFFFF));
    kv.set("src", src.file_name().unwrap_or_default().to_string_lossy());
    kv.set("stamp", stamp(&src));
    kv.save(&dir.join("info.txt")).map_err(|e| e.to_string())?;
    Ok(kv.s("name", &id))
}

/// Google's Monet pipeline: Celebi quantizer + Score on a small copy.
pub fn seed_of(s: &Surface) -> u32 {
    use material_colors::color::Rgb;
    let small = s.scaled(112, 84);
    let px: Vec<Rgb> = small.px.iter().map(|&p| Rgb::new((p >> 16) as u8, (p >> 8) as u8, p as u8)).collect();
    let c = material_colors::image::extract_color(&px);
    0xFF000000 | (c.red as u32) << 16 | (c.green as u32) << 8 | c.blue as u32
}

/// Drop caches whose source file was deleted, then rebuild the list.
pub fn cleanup() {
    let live: Vec<String> = sources().iter().map(|s| id_of(s)).collect();
    if let Ok(rd) = std::fs::read_dir(cache_root()) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if !live.contains(&id) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    refresh();
}

pub fn refresh() {
    let mut v = Vec::new();
    for src in sources() {
        let id = id_of(&src);
        let kv = Kv::load(&cache_dir(&id).join("info.txt"));
        if kv.0.is_empty() || !thumb_path(&id).exists() {
            continue;
        }
        let seed = u32::from_str_radix(kv.get("seed").unwrap_or("4C7A4E"), 16).unwrap_or(0x4C7A4E) | 0xFF000000;
        v.push(Wall { name: kv.s("name", &id), id, seed, src: kv.s("src", "") });
    }
    *LIST.write().unwrap() = Some(v);
}

pub fn list() -> Vec<Wall> {
    if LIST.read().unwrap().is_none() {
        refresh();
    }
    LIST.read().unwrap().clone().unwrap_or_default()
}

pub fn seed(id: &str) -> Option<u32> {
    list().iter().find(|w| w.id == id).map(|w| w.seed)
}

pub fn delete(id: &str) -> std::io::Result<()> {
    if let Some(w) = list().iter().find(|w| w.id == id) {
        std::fs::remove_file(folders::path(Folder::Wallpapers).join(&w.src))?;
    }
    let _ = std::fs::remove_dir_all(cache_dir(id));
    refresh();
    Ok(())
}

fn decode(id: &str) -> Option<Surface> {
    let w = list().into_iter().find(|w| w.id == id)?;
    let im = image::open(folders::path(Folder::Wallpapers).join(&w.src)).ok()?.to_rgba8();
    let s = Surface::from_rgba(im.as_raw(), im.width() as i32, im.height() as i32);
    let mut c = s.cover(crate::W, crate::H);
    for p in c.px.iter_mut() {
        *p |= 0xFF000000;
    }
    Some(c)
}

/// The wallpaper itself (decoded from the already-small picture on the card),
/// or a quiet tonal gradient when the folder is empty.
pub fn load(id: &str, th: &crate::theme::Theme) -> Surface {
    if let Some(s) = decode(id) {
        return s;
    }
    if let Some(first) = list().first() {
        if let Some(s) = decode(&first.id) {
            return s;
        }
    }
    let mut s = Surface::new(crate::W, crate::H);
    s.vgradient(crate::gfx::rect(0, 0, crate::W, crate::H), th.sc_low, th.surface_dim);
    s
}

/// Blurred copy for glass, cached on disk per strength (one strength kept).
pub fn blurred(id: &str, wall: &Surface, strength: i32) -> Surface {
    let strength = strength.clamp(0, 100);
    let dir = cache_dir(id);
    let p = dir.join(format!("blur_{strength}.qoi"));
    if let Some(s) = Surface::load_qoi(&p) {
        return s;
    }
    let b = wall.blur(strength);
    if dir.is_dir() {
        // one blurred copy on the card in total: the current wallpaper's
        if let Ok(rd) = std::fs::read_dir(cache_root()) {
            for d in rd.flatten() {
                for e in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                    if e.file_name().to_string_lossy().starts_with("blur_") {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
        let _ = b.save_qoi(&p);
    }
    b
}
