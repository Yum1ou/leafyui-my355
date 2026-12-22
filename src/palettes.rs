//! Named color themes (Catppuccin, Nord, Rosé Pine, …) mapped by hand onto the
//! Material 3 roles, so they keep their own character instead of being
//! regenerated from one accent color. Colors are the themes' published values.
use crate::gfx::mix;
use crate::theme::Theme;

/// One theme's palette: background ladder, text, accents.
#[derive(Clone)]
pub struct Pal {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    /// darkest .. lightest for dark themes, page .. deepest for light ones:
    /// crust, mantle, base, surface0, surface1, surface2
    pub bg: [u32; 6],
    pub text: u32,
    pub subtext: u32,
    pub muted: u32,
    pub primary: u32,
    pub secondary: u32,
    pub tertiary: u32,
    pub error: u32,
    /// a theme from the Themes folder made from one color: (seed, variant)
    pub seed: Option<(u32, &'static str)>,
}

macro_rules! pal {
    ($id:expr, $name:expr, $dark:expr, [$($bg:expr),*], $text:expr, $sub:expr, $muted:expr, $p:expr, $s:expr, $t:expr, $e:expr) => {
        Pal { id: $id, name: $name, dark: $dark, bg: [$($bg | 0xFF000000),*], text: $text | 0xFF000000, subtext: $sub | 0xFF000000, muted: $muted | 0xFF000000, primary: $p | 0xFF000000, secondary: $s | 0xFF000000, tertiary: $t | 0xFF000000, error: $e | 0xFF000000, seed: None }
    };
}

pub const PALETTES: &[Pal] = &[
    // Catppuccin (catppuccin.com/palette)
    pal!("ctp_mocha", "Catppuccin Mocha", true, [0x11111b, 0x181825, 0x1e1e2e, 0x313244, 0x45475a, 0x585b70], 0xcdd6f4, 0xbac2de, 0x7f849c, 0xcba6f7, 0x89b4fa, 0xf5c2e7, 0xf38ba8),
    pal!("ctp_macchiato", "Catppuccin Macchiato", true, [0x181926, 0x1e2030, 0x24273a, 0x363a4f, 0x494d64, 0x5b6078], 0xcad3f5, 0xb8c0e0, 0x8087a2, 0xc6a0f6, 0x8aadf4, 0xf5bde6, 0xed8796),
    pal!("ctp_frappe", "Catppuccin Frappé", true, [0x232634, 0x292c3c, 0x303446, 0x414559, 0x51576d, 0x626880], 0xc6d0f5, 0xb5bfe2, 0x838ba7, 0xca9ee6, 0x8caaee, 0xf4b8e4, 0xe78284),
    pal!("ctp_latte", "Catppuccin Latte", false, [0xeff1f5, 0xe6e9ef, 0xdce0e8, 0xccd0da, 0xbcc0cc, 0xacb0be], 0x4c4f69, 0x5c5f77, 0x8c8fa1, 0x8839ef, 0x1e66f5, 0xea76cb, 0xd20f39),
    // Nord (nordtheme.com)
    pal!("nord", "Nord", true, [0x242933, 0x2a303b, 0x2e3440, 0x3b4252, 0x434c5e, 0x4c566a], 0xeceff4, 0xd8dee9, 0x8a93a5, 0x88c0d0, 0x81a1c1, 0xb48ead, 0xbf616a),
    pal!("nord_light", "Nord Light", false, [0xeceff4, 0xe5e9f0, 0xd8dee9, 0xc9d0dc, 0xb8c1d0, 0xa6b0c2], 0x2e3440, 0x3b4252, 0x6b7487, 0x5e81ac, 0x4c7a8a, 0xb48ead, 0xbf616a),
    // Rosé Pine (rosepinetheme.com)
    pal!("rp_main", "Rosé Pine", true, [0x100e17, 0x15131f, 0x191724, 0x1f1d2e, 0x26233a, 0x403d52], 0xe0def4, 0x908caa, 0x6e6a86, 0xc4a7e7, 0x9ccfd8, 0xebbcba, 0xeb6f92),
    pal!("rp_moon", "Rosé Pine Moon", true, [0x1a1828, 0x1f1d30, 0x232136, 0x2a273f, 0x393552, 0x44415a], 0xe0def4, 0x908caa, 0x6e6a86, 0xc4a7e7, 0x9ccfd8, 0xea9a97, 0xeb6f92),
    pal!("rp_dawn", "Rosé Pine Dawn", false, [0xfaf4ed, 0xfffaf3, 0xf4ede8, 0xf2e9e1, 0xdfdad9, 0xcecacd], 0x575279, 0x797593, 0x9893a5, 0x907aa9, 0x286983, 0xd7827e, 0xb4637a),
    // Gruvbox (github.com/morhetz/gruvbox)
    pal!("gruvbox", "Gruvbox", true, [0x1d2021, 0x232323, 0x282828, 0x3c3836, 0x504945, 0x665c54], 0xebdbb2, 0xd5c4a1, 0x928374, 0xfabd2f, 0x83a598, 0x8ec07c, 0xfb4934),
    pal!("gruvbox_light", "Gruvbox Light", false, [0xfbf1c7, 0xf9f5d7, 0xebdbb2, 0xd5c4a1, 0xbdae93, 0xa89984], 0x3c3836, 0x504945, 0x7c6f64, 0xaf3a03, 0x076678, 0x427b58, 0x9d0006),
    // Dracula (draculatheme.com)
    pal!("dracula", "Dracula", true, [0x191a21, 0x21222c, 0x282a36, 0x343746, 0x44475a, 0x565a72], 0xf8f8f2, 0xd6d6e0, 0x6272a4, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xff5555),
    // Tokyo Night (github.com/folke/tokyonight.nvim)
    pal!("tokyo_night", "Tokyo Night", true, [0x111219, 0x16161e, 0x1a1b26, 0x232433, 0x292e42, 0x414868], 0xc0caf5, 0xa9b1d6, 0x565f89, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xf7768e),
    pal!("tokyo_storm", "Tokyo Night Storm", true, [0x1a1d2b, 0x1f2335, 0x24283b, 0x292e42, 0x343a55, 0x414868], 0xc0caf5, 0xa9b1d6, 0x565f89, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xf7768e),
    // Everforest (github.com/sainnhe/everforest)
    pal!("everforest", "Everforest", true, [0x1e2326, 0x232a2e, 0x2d353b, 0x343f44, 0x3d484d, 0x475258], 0xd3c6aa, 0xbdb39b, 0x859289, 0xa7c080, 0x7fbbb3, 0xd699b6, 0xe67e80),
    pal!("everforest_light", "Everforest Light", false, [0xfdf6e3, 0xf4f0d9, 0xefebd4, 0xe6e2cc, 0xe0dcc7, 0xbdc3af], 0x5c6a72, 0x708089, 0x939f91, 0x8da101, 0x3a94c5, 0xdf69ba, 0xf85552),
    // Solarized (ethanschoonover.com/solarized)
    pal!("solarized", "Solarized", true, [0x00212b, 0x002731, 0x002b36, 0x073642, 0x0d4352, 0x184f5e], 0x93a1a1, 0x839496, 0x586e75, 0x268bd2, 0x2aa198, 0xd33682, 0xdc322f),
    pal!("solarized_light", "Solarized Light", false, [0xfdf6e3, 0xf7f0dc, 0xeee8d5, 0xe4ddc8, 0xd8d1bc, 0xc9c2ad], 0x586e75, 0x657b83, 0x93a1a1, 0x268bd2, 0x2aa198, 0xd33682, 0xdc322f),
    // Kanagawa (github.com/rebelot/kanagawa.nvim)
    pal!("kanagawa", "Kanagawa Wave", true, [0x16161d, 0x1a1a22, 0x1f1f28, 0x2a2a37, 0x363646, 0x54546d], 0xdcd7ba, 0xc8c093, 0x727169, 0x7e9cd8, 0x957fb8, 0x98bb6c, 0xe46876),
    pal!("kanagawa_dragon", "Kanagawa Dragon", true, [0x0d0c0c, 0x12120f, 0x181616, 0x282727, 0x393836, 0x625e5a], 0xc5c9c5, 0xc8c093, 0x737c73, 0x8ba4b0, 0xa292a3, 0x87a987, 0xc4746e),
    pal!("kanagawa_lotus", "Kanagawa Lotus", false, [0xf2ecbc, 0xe7dba0, 0xe5ddb0, 0xe4d794, 0xdcd5ac, 0xc9cbd1], 0x545464, 0x43436c, 0x8a8980, 0x4d699b, 0x624c83, 0x6f894e, 0xc84053),
    // One Dark (Atom)
    pal!("one_dark", "One Dark", true, [0x1b1d23, 0x21252b, 0x282c34, 0x2c313a, 0x3e4451, 0x4b5263], 0xabb2bf, 0x9da5b4, 0x5c6370, 0x61afef, 0xc678dd, 0x98c379, 0xe06c75),
    // Pride: soft violet, warm orange and sky blue on a quiet dark base
    pal!("pride", "Pride", true, [0x121016, 0x17141c, 0x1c1922, 0x27232f, 0x332e3d, 0x403a4c], 0xece6f2, 0xc9c0d4, 0x8a8197, 0xc79bff, 0xffa36c, 0x6ec8ff, 0xff6b6b),
    pal!("trans", "Trans", true, [0x111419, 0x161a20, 0x1b2027, 0x252b34, 0x313842, 0x3e4651], 0xf2f5fa, 0xcfd7e3, 0x8b95a5, 0x5bcefa, 0xf5a9b8, 0xffffff, 0xff6b81),
    pal!("trans_light", "Trans Light", false, [0xfbf8fa, 0xf5eef2, 0xeee4eb, 0xe3d6df, 0xd6c6d1, 0xc6b4c1], 0x26212a, 0x4a4250, 0x857a8a, 0x1b87b8, 0xc4587a, 0x3aa9d9, 0xc0283f),
];

pub fn get(id: &str) -> Option<&'static Pal> {
    PALETTES.iter().find(|p| p.id == id).or_else(|| USER.read().unwrap().1.iter().copied().find(|p| p.id == id))
}

// ------------------------------------------------------------------ the Themes folder
/// Themes the user made: (folder stamp, themes). Parsed again only when the
/// files change; each costs a few hundred bytes, kept for the whole run.
static USER: std::sync::RwLock<(String, Vec<&'static Pal>)> = std::sync::RwLock::new((String::new(), Vec::new()));

/// The user's own themes, sorted by name.
pub fn user() -> Vec<&'static Pal> {
    USER.read().unwrap().1.clone()
}

fn color(v: &str) -> Option<u32> {
    let h = v.trim().trim_start_matches('#');
    let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect::<String>() } else { h.to_string() };
    (h.len() == 6).then(|| u32::from_str_radix(&h, 16).ok()).flatten().map(|c| c | 0xFF000000)
}

/// Turn the hue of a color (for a missing secondary/tertiary accent).
fn hue_shift(c: u32, deg: f32) -> u32 {
    let (r, g, b) = ((c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let d = mx - mn;
    let mut h = if d == 0.0 { 0.0 } else if mx == r { 60.0 * (((g - b) / d) % 6.0) } else if mx == g { 60.0 * ((b - r) / d + 2.0) } else { 60.0 * ((r - g) / d + 4.0) };
    h = (h + deg).rem_euclid(360.0);
    let (sat, val) = (if mx == 0.0 { 0.0 } else { d / mx }, mx);
    let cc = val * sat;
    let x = cc * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match (h / 60.0) as i32 {
        0 => (cc, x, 0.0),
        1 => (x, cc, 0.0),
        2 => (0.0, cc, x),
        3 => (0.0, x, cc),
        4 => (x, 0.0, cc),
        _ => (cc, 0.0, x),
    };
    let m = val - cc;
    let to = |v: f32| (((v + m) * 255.0).round() as u32).min(255);
    0xFF000000 | to(r1) << 16 | to(g1) << 8 | to(b1)
}

/// One theme file: `key = value` lines, # for comments. See the read-me.
fn parse_user(stem: &str, src: &str) -> Option<Pal> {
    let mut kv = std::collections::HashMap::new();
    for l in src.lines() {
        let l = l.trim();
        if l.starts_with('#') || l.is_empty() {
            continue;
        }
        if let Some((k, v)) = l.split_once(['=', ':']) {
            // a "# comment" after a value
            let v = v.trim().split(" #").next().unwrap_or("").trim();
            kv.insert(k.trim().to_lowercase(), v.to_string());
        }
    }
    let c = |k: &str| kv.get(k).and_then(|v| color(v));
    let yes = |k: &str| kv.get(k).map(|v| matches!(v.to_lowercase().as_str(), "yes" | "true" | "1" | "on" | "tak" | "ja" | "sí" | "si" | "oui" | "sim" | "ano"));
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let id = leak(format!("user:{stem}"));
    let name = leak(kv.get("name").filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| stem.to_string()));
    let bg = c("background").or_else(|| c("bg"));
    let primary = c("primary").or_else(|| c("accent"));
    let Some(bg) = bg else {
        // one color: the Material generator makes the rest
        let seed = c("seed").or_else(|| c("color")).or(primary)?;
        let variant = kv.get("variant").map(|v| v.to_lowercase()).filter(|v| crate::theme::VARIANTS.iter().any(|x| x.0 == v)).unwrap_or_else(|| "expressive".into());
        let dark = yes("dark").unwrap_or(true);
        return Some(Pal { id, name, dark, bg: [0; 6], text: 0, subtext: 0, muted: 0, primary: seed, secondary: 0, tertiary: 0, error: 0, seed: Some((seed, leak(variant))) });
    };
    let dark = yes("dark").unwrap_or(lum(bg) < 0.25);
    let text = c("text").unwrap_or(on(bg, 0xFF1C1B20, 0xFFEDEAF0));
    let primary = primary.unwrap_or(if dark { 0xFF9FC5FF } else { 0xFF2D5FA8 });
    let surface = c("surface");
    let k = |t: f32| mix(bg, text, t);
    let mut ladder = if dark { [mix(bg, 0xFF000000, 0.40), mix(bg, 0xFF000000, 0.20), bg, k(0.08), k(0.15), k(0.24)] } else { [bg, k(0.04), k(0.08), k(0.14), k(0.20), k(0.28)] };
    if let Some(sf) = surface {
        let m = |t: f32| mix(sf, text, t);
        if dark {
            ladder[3] = sf;
            ladder[4] = m(0.08);
            ladder[5] = m(0.16);
        } else {
            ladder[2] = sf;
            ladder[3] = m(0.06);
            ladder[4] = m(0.12);
            ladder[5] = m(0.20);
        }
    }
    Some(Pal {
        id,
        name,
        dark,
        bg: ladder,
        text,
        subtext: c("subtext").unwrap_or(mix(text, bg, 0.25)),
        muted: c("muted").unwrap_or(mix(text, bg, 0.50)),
        primary,
        secondary: c("secondary").unwrap_or(hue_shift(primary, 40.0)),
        tertiary: c("tertiary").unwrap_or(hue_shift(primary, -60.0)),
        error: c("error").unwrap_or(if dark { 0xFFF2B8B5 } else { 0xFFB3261E }),
        seed: None,
    })
}

/// Read the Themes folder if anything there changed (a few stats otherwise).
pub fn load_user() {
    let dir = crate::folders::path(crate::folders::Folder::Themes);
    let mut files: Vec<(String, std::path::PathBuf)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let p = e.path();
            let ok = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")) && !crate::folders::is_readme(&name) && !name.starts_with('.');
            ok.then_some((name, p))
        })
        .collect();
    files.sort();
    let stamp: String = files
        .iter()
        .map(|(n, p)| {
            let m = std::fs::metadata(p).ok();
            format!("{n}:{}:{};", m.as_ref().map(|m| m.len()).unwrap_or(0), m.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0))
        })
        .collect();
    if USER.read().unwrap().0 == stamp && !stamp.is_empty() {
        return;
    }
    let mut v: Vec<&'static Pal> = files
        .iter()
        .filter_map(|(n, p)| {
            let src = std::fs::read_to_string(p).ok()?;
            let stem = n.rsplit_once('.').map(|x| x.0).unwrap_or(n);
            parse_user(stem, src.trim_start_matches('\u{feff}')).map(|pal| &*Box::leak(Box::new(pal)))
        })
        .collect();
    v.sort_by_key(|p| p.name.to_lowercase());
    *USER.write().unwrap() = (stamp, v);
}

fn lum(c: u32) -> f32 {
    let f = |v: u32| {
        let x = v as f32 / 255.0;
        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c >> 16 & 255) + 0.7152 * f(c >> 8 & 255) + 0.0722 * f(c & 255)
}

fn contrast(a: u32, b: u32) -> f32 {
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The better of two text colors on `bg`.
fn on(bg: u32, dark_text: u32, light_text: u32) -> u32 {
    if contrast(bg, dark_text) >= contrast(bg, light_text) { dark_text } else { light_text }
}

impl Pal {
    pub fn theme(&self) -> Theme {
        if let Some((seed, variant)) = self.seed {
            let mode = if self.dark { crate::theme::ThemeMode::Dark } else { crate::theme::ThemeMode::Light };
            return crate::theme::build(seed, variant, mode, 0);
        }
        let [b0, b1, b2, b3, b4, b5] = self.bg;
        let ink = if self.dark { b0 } else { 0xFF101014 };
        let paper = if self.dark { self.text } else { 0xFFFFFFFF };
        let base = if self.dark { b2 } else { b0 };
        // container: the accent sunk into the background; its text: the accent pulled toward the text color
        let cont = |c: u32| if self.dark { mix(base, c, 0.30) } else { mix(base, c, 0.20) };
        // text on a container: the accent, pulled toward the text color until it reads (4.5:1)
        let on_cont = |c: u32| {
            let to = if self.dark { self.text } else { 0xFF000000 };
            let bg = cont(c);
            let mut t = if self.dark { 0.35 } else { 0.45 };
            while t < 1.0 && contrast(bg, mix(c, to, t)) < 4.5 {
                t += 0.08;
            }
            mix(c, to, t.min(1.0))
        };
        let solid = |c: u32| c;
        let (sc_lowest, sc_low, sc, sc_high, sc_highest, dim, bright) = if self.dark {
            (b0, b1, mix(b2, b3, 0.45), b3, b4, b1, b5)
        } else {
            (mix(b0, 0xFFFFFFFF, 0.6), b0, b1, b2, b3, b2, mix(b0, 0xFFFFFFFF, 0.6))
        };
        Theme {
            dark: self.dark,
            seed: self.primary,
            primary: solid(self.primary),
            on_primary: on(self.primary, ink, paper),
            primary_container: cont(self.primary),
            on_primary_container: on_cont(self.primary),
            secondary: self.secondary,
            on_secondary: on(self.secondary, ink, paper),
            secondary_container: cont(self.secondary),
            on_secondary_container: on_cont(self.secondary),
            tertiary: self.tertiary,
            on_tertiary: on(self.tertiary, ink, paper),
            tertiary_container: cont(self.tertiary),
            on_tertiary_container: on_cont(self.tertiary),
            error: self.error,
            on_error: on(self.error, ink, paper),
            error_container: cont(self.error),
            on_error_container: on_cont(self.error),
            surface: base,
            on_surface: self.text,
            on_surface_variant: self.subtext,
            surface_dim: dim,
            surface_bright: bright,
            sc_lowest,
            sc_low,
            sc,
            sc_high,
            sc_highest,
            outline: self.muted,
            outline_variant: if self.dark { b5 } else { b4 },
            inverse_surface: self.text,
            inverse_on_surface: base,
            inverse_primary: if self.dark { mix(self.primary, 0xFF000000, 0.45) } else { mix(self.primary, 0xFFFFFFFF, 0.5) },
            primary_fixed: mix(self.primary, 0xFFFFFFFF, 0.55),
            primary_fixed_dim: mix(self.primary, 0xFFFFFFFF, 0.25),
            on_primary_fixed: mix(self.primary, 0xFF000000, 0.75),
            tertiary_fixed: mix(self.tertiary, 0xFFFFFFFF, 0.55),
            tertiary_fixed_dim: mix(self.tertiary, 0xFFFFFFFF, 0.25),
            on_tertiary_fixed: mix(self.tertiary, 0xFF000000, 0.75),
        }
    }
}

// ------------------------------------------------------------------ pride flags
/// Flags for the leaf logo (easter egg): stripes top to bottom.
pub const FLAGS: &[(&str, &str, &[u32])] = &[
    ("trans", "Transgender", &[0x5BCEFA, 0xF5A9B8, 0xFFFFFF, 0xF5A9B8, 0x5BCEFA]),
    ("rainbow", "Rainbow", &[0xE40303, 0xFF8C00, 0xFFED00, 0x008026, 0x004DFF, 0x750787]),
    ("lesbian", "Lesbian", &[0xD52D00, 0xEF7627, 0xFF9A56, 0xFFFFFF, 0xD162A4, 0xB55690, 0xA30262]),
    ("gay", "Gay", &[0x078D70, 0x26CEAA, 0x98E8C1, 0xFFFFFF, 0x7BADE2, 0x5049CC, 0x3D1A78]),
    ("bi", "Bisexual", &[0xD60270, 0xD60270, 0x9B4F96, 0x0038A8, 0x0038A8]),
    ("pan", "Pansexual", &[0xFF218C, 0xFFD800, 0x21B1FF]),
    ("nonbinary", "Non-binary", &[0xFCF434, 0xFFFFFF, 0x9C59D1, 0x2C2C2C]),
    ("ace", "Asexual", &[0x000000, 0xA3A3A3, 0xFFFFFF, 0x800080]),
    ("aro", "Aromantic", &[0x3DA542, 0xA7D379, 0xFFFFFF, 0xA9A9A9, 0x000000]),
    ("genderfluid", "Genderfluid", &[0xFF76A4, 0xFFFFFF, 0xC011D7, 0x000000, 0x2F3CBE]),
    ("agender", "Agender", &[0x000000, 0xBCC4C7, 0xFFFFFF, 0xB9F484, 0xFFFFFF, 0xBCC4C7, 0x000000]),
    ("intersex", "Intersex", &[0xFFD800, 0xFFD800, 0x7902AA, 0xFFD800, 0xFFD800]),
];

pub fn flag(id: &str) -> Option<&'static [u32]> {
    FLAGS.iter().find(|f| f.0 == id).map(|f| f.2)
}

/// The Pride theme tinted by a flag: its three most colorful stripes become
/// primary, secondary and tertiary (lifted so they read on the dark base).
pub fn pride_from_flag(base: &Pal, stripes: &[u32]) -> Pal {
    let hsl = |c: u32| {
        let (r, g, b) = (((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        (mx - mn, (mx + mn) / 2.0)
    };
    let mut cols: Vec<u32> = Vec::new();
    for &c in stripes {
        if !cols.contains(&c) {
            cols.push(c);
        }
    }
    // colorful first; grays and white only when the flag has nothing else
    cols.sort_by(|a, b| hsl(*b).0.partial_cmp(&hsl(*a).0).unwrap());
    let lift = |c: u32| {
        let (sat, l) = hsl(c);
        let c = 0xFF000000 | c;
        if sat < 0.15 {
            mix(c, 0xFFE8E0F0, 0.6) // gray or black stripe: a soft light lilac-gray
        } else if l < 0.62 {
            mix(c, 0xFFFFFFFF, ((0.62 - l) * 1.3).min(0.55))
        } else {
            c
        }
    };
    let pick = |i: usize| lift(cols[i.min(cols.len() - 1)]);
    let mut p = base.clone();
    p.primary = pick(0);
    p.secondary = pick(1);
    p.tertiary = pick(2);
    p
}
