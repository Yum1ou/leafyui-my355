//! UI strings. US English is built into the binary; every other language is a
//! plain `key = value` file in res/lang/<code>.txt, so adding one needs no rebuild.
//! Missing keys fall back to English.
use std::collections::HashMap;
use std::sync::RwLock;

use crate::util::{paths, read_string};

static EN: &str = include_str!("../sdcard/.leafyui/res/lang/en.txt");

struct Table {
    code: String,
    map: HashMap<&'static str, &'static str>,
}

static T: RwLock<Option<Table>> = RwLock::new(None);

fn unescape(v: &str) -> String {
    v.replace("\\n", "\n").replace("\\t", "\t")
}

/// Parse a language file. Strings are leaked: tables change only when the
/// user picks another language, and a table is a few KB.
fn parse(src: &'static str, map: &mut HashMap<&'static str, &'static str>) {
    for line in src.lines() {
        let l = line.trim_start();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        let k = k.trim();
        let v = v.trim();
        let v: &'static str = if v.contains('\\') { Box::leak(unescape(v).into_boxed_str()) } else { v };
        // keys come from a 'static source as well
        map.insert(k, v);
    }
}

fn leak_file(code: &str) -> Option<&'static str> {
    let s = read_string(&paths().res.join("lang").join(format!("{code}.txt")))?;
    Some(Box::leak(s.into_boxed_str()))
}

pub fn set_lang(code: &str) {
    let mut map = HashMap::with_capacity(512);
    parse(EN, &mut map);
    if code != "en" {
        if let Some(src) = leak_file(code) {
            parse(src, &mut map);
        }
    }
    *T.write().unwrap() = Some(Table { code: code.to_string(), map });
}

pub fn lang() -> String {
    T.read().unwrap().as_ref().map(|t| t.code.clone()).unwrap_or_else(|| "en".into())
}

pub fn tr(key: &str) -> &'static str {
    {
        let g = T.read().unwrap();
        if let Some(t) = g.as_ref() {
            if let Some(v) = t.map.get(key) {
                return v;
            }
            crate::logln!("i18n: missing {key}");
            return Box::leak(key.to_string().into_boxed_str());
        }
    }
    set_lang("en");
    tr(key)
}

/// Fill `{}` placeholders in order.
pub fn fill(pattern: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut it = args.iter();
    let mut rest = pattern;
    while let Some(i) = rest.find("{}") {
        out.push_str(&rest[..i]);
        if let Some(a) = it.next() {
            out.push_str(a);
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

/// Plural category of `n` in the current language: "one", "few" or "many"/"other".
pub fn plural_key(key: &str, n: i64) -> String {
    let code = lang();
    let cat = match code.as_str() {
        "pl" => {
            let (m10, m100) = (n % 10, n % 100);
            if n == 1 {
                "one"
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                "few"
            } else {
                "many"
            }
        }
        "cs" => {
            if n == 1 {
                "one"
            } else if (2..=4).contains(&n) {
                "few"
            } else {
                "many"
            }
        }
        "fr" | "pt" => {
            if n <= 1 {
                "one"
            } else {
                "many"
            }
        }
        _ => {
            if n == 1 {
                "one"
            } else {
                "many"
            }
        }
    };
    let k = format!("{key}.{cat}");
    let has = T.read().unwrap().as_ref().is_some_and(|t| t.map.contains_key(k.as_str()));
    if has || cat == "many" {
        k
    } else {
        format!("{key}.many")
    }
}

/// "{} games" with the right plural form.
pub fn plural(key: &str, n: i64) -> String {
    fill(tr(&plural_key(key, n)), &[n.to_string()])
}

/// Every installed language: (code, name in that language), English first.
pub fn languages() -> Vec<(String, String)> {
    static CACHE: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    CACHE.get_or_init(scan_languages).clone()
}

fn scan_languages() -> Vec<(String, String)> {
    let mut v = vec![("en".to_string(), "English (US)".to_string())];
    if let Ok(rd) = std::fs::read_dir(paths().res.join("lang")) {
        let mut more: Vec<(String, String)> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let code = name.strip_suffix(".txt")?.to_string();
                if code == "en" {
                    return None;
                }
                let src = read_string(&e.path())?;
                let title = src
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("lang.name").and_then(|r| r.trim_start().strip_prefix('=')).map(|r| r.trim().to_string()))
                    .unwrap_or_else(|| code.clone());
                Some((code, title))
            })
            .collect();
        more.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        v.extend(more);
    }
    v
}

/// One key looked up in every language file (folder names in all languages,
/// so a folder can be renamed when the language changes).
pub fn all_values(key: &str) -> Vec<String> {
    static CACHE: std::sync::Mutex<Vec<(String, Vec<String>)>> = std::sync::Mutex::new(Vec::new());
    if let Some(v) = CACHE.lock().unwrap().iter().find(|e| e.0 == key) {
        return v.1.clone();
    }
    let v = scan_values(key);
    CACHE.lock().unwrap().push((key.to_string(), v.clone()));
    v
}

fn scan_values(key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |src: &str| {
        for l in src.lines() {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim() == key {
                    let v = v.trim().to_string();
                    if !v.is_empty() && !out.contains(&v) {
                        out.push(v);
                    }
                }
            }
        }
    };
    push(EN);
    if let Ok(rd) = std::fs::read_dir(paths().res.join("lang")) {
        for e in rd.flatten() {
            if let Some(s) = read_string(&e.path()) {
                push(&s);
            }
        }
    }
    out
}

#[macro_export]
macro_rules! t {
    ($k:expr) => {
        $crate::i18n::tr($k)
    };
    ($k:expr, $($a:expr),+ $(,)?) => {
        $crate::i18n::fill($crate::i18n::tr($k), &[$(($a).to_string()),+])
    };
}
