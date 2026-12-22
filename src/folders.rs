//! The visible folders on the SD card (games, wallpapers, fonts, music, themes).
//! Their names follow the UI language; when the language changes they are renamed
//! (contents kept), and each gets a short read-me in that language.
use std::path::PathBuf;
use std::sync::RwLock;

use crate::util::{paths, write_str};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Folder {
    Ports,
    Wallpapers,
    Fonts,
    Music,
    Themes,
    Icons,
    Shots,
}
pub const ALL: [Folder; 7] = [Folder::Ports, Folder::Wallpapers, Folder::Fonts, Folder::Music, Folder::Themes, Folder::Icons, Folder::Shots];

impl Folder {
    fn key(self) -> &'static str {
        match self {
            Folder::Ports => "folder.ports",
            Folder::Wallpapers => "folder.wallpapers",
            Folder::Fonts => "folder.fonts",
            Folder::Music => "folder.music",
            Folder::Themes => "folder.themes",
            Folder::Icons => "folder.icons",
            Folder::Shots => "folder.shots",
        }
    }
    /// Names this folder had in earlier versions (moved over at boot).
    fn legacy(self) -> &'static [&'static str] {
        match self {
            Folder::Ports => &["Ports", "Porty", "Port"],
            _ => &[],
        }
    }
    fn readme_key(self) -> &'static str {
        match self {
            Folder::Ports => "readme.ports",
            Folder::Wallpapers => "readme.wallpapers",
            Folder::Fonts => "readme.fonts",
            Folder::Music => "readme.music",
            Folder::Themes => "readme.themes",
            Folder::Icons => "readme.icons",
            Folder::Shots => "readme.shots",
        }
    }
}

static NAMES: RwLock<Option<[String; 7]>> = RwLock::new(None);

pub fn name(f: Folder) -> String {
    if let Some(n) = NAMES.read().unwrap().as_ref() {
        return n[f as usize].clone();
    }
    crate::t!(f.key()).to_string()
}

pub fn path(f: Folder) -> PathBuf {
    paths().root.join(name(f))
}

/// Names of read-me files in any language (skipped by the installers).
pub fn is_readme(file_name: &str) -> bool {
    let l = file_name.to_lowercase();
    crate::i18n::all_values("folder.readme").iter().any(|r| r.to_lowercase() == l)
        || l == "readme.txt"
        || l == "przeczytaj.txt"
        || l.ends_with(".md")
}

fn move_contents(from: &std::path::Path, to: &std::path::Path) {
    if let Ok(rd) = std::fs::read_dir(from) {
        for e in rd.flatten() {
            let dst = to.join(e.file_name());
            if !dst.exists() {
                let _ = std::fs::rename(e.path(), dst);
            } else if is_readme(&e.file_name().to_string_lossy()) {
                // the new folder has its own read-me
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let _ = std::fs::remove_dir(from);
}

/// Make the folders match the current language. Cheap: a few stats at boot.
pub fn sync() {
    let root = &paths().root;
    let mut names: [String; 7] = Default::default();
    let readmes = crate::i18n::all_values("folder.readme");
    for f in ALL {
        let want = crate::t!(f.key()).to_string();
        let target = root.join(&want);
        let mut aliases = crate::i18n::all_values(f.key());
        aliases.extend(f.legacy().iter().map(|s| s.to_string()));
        for alias in aliases {
            if alias == want {
                continue;
            }
            let a = root.join(&alias);
            if a.is_dir() {
                if target.exists() {
                    move_contents(&a, &target);
                } else if std::fs::rename(&a, &target).is_err() {
                    move_contents(&a, &target);
                }
            }
        }
        if !target.exists() {
            let _ = std::fs::create_dir_all(&target);
            if f == Folder::Themes {
                // a ready theme to copy and change
                write_str(&target.join("Sakura.txt"), EXAMPLE_THEME);
            }
        }
        // one read-me, in the current language
        let readme = crate::t!("folder.readme");
        for r in &readmes {
            if r != readme {
                let _ = std::fs::remove_file(target.join(r));
            }
        }
        let text = crate::t!(f.readme_key()).replace("{folder}", &want);
        let p = target.join(readme);
        if crate::util::read_string(&p).as_deref() != Some(text.as_str()) {
            write_str(&p, &text);
        }
        names[f as usize] = want;
    }
    *NAMES.write().unwrap() = Some(names);
    crate::palettes::load_user();
}

const EXAMPLE_THEME: &str = "# An example theme: copy this file, rename it and change the colors.
# Everything about the format is in the read-me next to it.
name = Sakura
dark = yes
background = #1f1a22
surface = #2c2430
text = #f6e9f0
subtext = #cdb8c5
primary = #ff9ec4
secondary = #c4a8ff
tertiary = #94d8c6
";
