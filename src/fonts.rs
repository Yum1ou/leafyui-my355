//! User fonts: any .ttf/.otf dropped into the Fonts folder can be picked in
//! Settings. Variable fonts get the same weights as the built-in faces.
use std::path::PathBuf;
use std::sync::RwLock;

use crate::folders::{self, Folder};

static LIST: RwLock<Option<Vec<(String, String)>>> = RwLock::new(None);

pub const BUILTIN: &str = "Google Sans Flex";

fn family(data: &[u8]) -> Option<String> {
    let face = rustybuzz::ttf_parser::Face::parse(data, 0).ok()?;
    let names = face.names();
    // prefer typographic family (16), then family (1)
    for id in [16u16, 1] {
        for n in names {
            if n.name_id == id && n.is_unicode() {
                if let Some(s) = n.to_string() {
                    if !s.trim().is_empty() {
                        return Some(s);
                    }
                }
            }
        }
    }
    None
}

pub fn refresh() {
    let mut v = vec![(String::new(), BUILTIN.to_string())];
    let mut files: Vec<PathBuf> = std::fs::read_dir(folders::path(Folder::Fonts))
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ttf") || x.eq_ignore_ascii_case("otf"))).collect())
        .unwrap_or_default();
    files.sort();
    for f in files {
        let id = f.file_name().unwrap_or_default().to_string_lossy().to_string();
        let name = std::fs::read(&f).ok().and_then(|d| family(&d)).unwrap_or_else(|| f.file_stem().unwrap_or_default().to_string_lossy().replace(['_', '-'], " "));
        v.push((id, name));
    }
    *LIST.write().unwrap() = Some(v);
}

/// (id, display name); id "" is the built-in font.
pub fn list() -> Vec<(String, String)> {
    if LIST.read().unwrap().is_none() {
        refresh();
    }
    LIST.read().unwrap().clone().unwrap_or_default()
}

pub fn name(id: &str) -> String {
    list().into_iter().find(|f| f.0 == id).map(|f| f.1).unwrap_or_else(|| BUILTIN.to_string())
}

pub fn path(id: &str) -> Option<PathBuf> {
    if id.is_empty() || id.contains('/') || id.contains("..") {
        return None;
    }
    let p = folders::path(Folder::Fonts).join(id);
    p.is_file().then_some(p)
}
