//! Theme (Material 3 dynamic color computed on the console from the wallpaper's
//! seed color) and user settings.
use std::sync::{LazyLock, RwLock};

use crate::util::{paths, Kv};

#[derive(Clone, Default, Debug)]
pub struct Theme {
    pub dark: bool,
    pub seed: u32,
    pub primary: u32,
    pub on_primary: u32,
    pub primary_container: u32,
    pub on_primary_container: u32,
    pub secondary: u32,
    pub on_secondary: u32,
    pub secondary_container: u32,
    pub on_secondary_container: u32,
    pub tertiary: u32,
    pub on_tertiary: u32,
    pub tertiary_container: u32,
    pub on_tertiary_container: u32,
    pub error: u32,
    pub on_error: u32,
    pub error_container: u32,
    pub on_error_container: u32,
    pub surface: u32,
    pub on_surface: u32,
    pub on_surface_variant: u32,
    pub surface_dim: u32,
    pub surface_bright: u32,
    pub sc_lowest: u32,
    pub sc_low: u32,
    pub sc: u32,
    pub sc_high: u32,
    pub sc_highest: u32,
    pub outline: u32,
    pub outline_variant: u32,
    pub inverse_surface: u32,
    pub inverse_on_surface: u32,
    pub inverse_primary: u32,
    pub primary_fixed: u32,
    pub primary_fixed_dim: u32,
    pub on_primary_fixed: u32,
    pub tertiary_fixed: u32,
    pub tertiary_fixed_dim: u32,
    pub on_tertiary_fixed: u32,
}

/// Color styles (Android's "wallpaper colors" options), id + i18n key.
pub const VARIANTS: [(&str, &str); 9] = [
    ("expressive", "variant.expressive"),
    ("tonal_spot", "variant.tonal_spot"),
    ("fruit_salad", "variant.fruit_salad"),
    ("vibrant", "variant.vibrant"),
    ("rainbow", "variant.rainbow"),
    ("fidelity", "variant.fidelity"),
    ("content", "variant.content"),
    ("neutral", "variant.neutral"),
    ("monochrome", "variant.monochrome"),
];

pub const DEFAULT_SEED: u32 = 0xFF4C7A4E; // leafy green

fn argb(c: material_colors::color::Rgb) -> u32 {
    0xFF000000 | (c.red as u32) << 16 | (c.green as u32) << 8 | c.blue as u32
}

/// Build all roles for a seed. Costs well under a millisecond: done on theme change only.
pub fn build(seed: u32, variant: &str, mode: ThemeMode, contrast: i32) -> Theme {
    use material_colors::color::Rgb;
    use material_colors::dynamic_color::{DynamicScheme, Variant};
    let v = match variant {
        "tonal_spot" => Variant::TonalSpot,
        "fruit_salad" => Variant::FruitSalad,
        "vibrant" => Variant::Vibrant,
        "rainbow" => Variant::Rainbow,
        "fidelity" => Variant::Fidelity,
        "content" => Variant::Content,
        "neutral" => Variant::Neutral,
        "monochrome" => Variant::Monochrome,
        _ => Variant::Expressive,
    };
    let dark = mode != ThemeMode::Light;
    let c = [0.0, 0.5, 1.0][contrast.clamp(0, 2) as usize];
    let src = Rgb::new((seed >> 16) as u8, (seed >> 8) as u8, seed as u8);
    let s = DynamicScheme::by_variant(src, &v, dark, Some(c));
    let mut t = Theme {
        dark,
        seed,
        primary: argb(s.primary()),
        on_primary: argb(s.on_primary()),
        primary_container: argb(s.primary_container()),
        on_primary_container: argb(s.on_primary_container()),
        secondary: argb(s.secondary()),
        on_secondary: argb(s.on_secondary()),
        secondary_container: argb(s.secondary_container()),
        on_secondary_container: argb(s.on_secondary_container()),
        tertiary: argb(s.tertiary()),
        on_tertiary: argb(s.on_tertiary()),
        tertiary_container: argb(s.tertiary_container()),
        on_tertiary_container: argb(s.on_tertiary_container()),
        error: argb(s.error()),
        on_error: argb(s.on_error()),
        error_container: argb(s.error_container()),
        on_error_container: argb(s.on_error_container()),
        surface: argb(s.surface()),
        on_surface: argb(s.on_surface()),
        on_surface_variant: argb(s.on_surface_variant()),
        surface_dim: argb(s.surface_dim()),
        surface_bright: argb(s.surface_bright()),
        sc_lowest: argb(s.surface_container_lowest()),
        sc_low: argb(s.surface_container_low()),
        sc: argb(s.surface_container()),
        sc_high: argb(s.surface_container_high()),
        sc_highest: argb(s.surface_container_highest()),
        outline: argb(s.outline()),
        outline_variant: argb(s.outline_variant()),
        inverse_surface: argb(s.inverse_surface()),
        inverse_on_surface: argb(s.inverse_on_surface()),
        inverse_primary: argb(s.inverse_primary()),
        primary_fixed: argb(s.primary_fixed()),
        primary_fixed_dim: argb(s.primary_fixed_dim()),
        on_primary_fixed: argb(s.on_primary_fixed()),
        tertiary_fixed: argb(s.tertiary_fixed()),
        tertiary_fixed_dim: argb(s.tertiary_fixed_dim()),
        on_tertiary_fixed: argb(s.on_tertiary_fixed()),
    };
    if mode == ThemeMode::ExtraDark {
        // Extra dark: surfaces drop to near black (OLED-like), colored roles stay
        let n = &s.neutral_palette;
        let tone = |x: i32| argb(n.tone(x));
        t.surface = tone(2);
        t.surface_dim = tone(2);
        t.sc_lowest = tone(0);
        t.sc_low = tone(4);
        t.sc = tone(6);
        t.sc_high = tone(10);
        t.sc_highest = tone(15);
        t.surface_bright = tone(18);
    }
    t
}

/// Theme for the current settings (seed from the selected wallpaper).
pub fn current(st: &Settings) -> Theme {
    if let Some(p) = crate::palettes::get(&st.palette) {
        // the Pride theme wears the flag picked for the logo
        if p.id == "pride" {
            if let Some(f) = crate::palettes::flag(&st.pride_logo) {
                return crate::palettes::pride_from_flag(p, f).theme();
            }
        }
        return p.theme();
    }
    let seed = crate::walls::seed(&st.wallpaper).unwrap_or(DEFAULT_SEED);
    build(seed, &st.variant, st.mode, st.contrast)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AnimMode {
    Off = 0,
    Spring = 1,
    Quad = 2,
    Linear = 3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeMode {
    Dark = 0,
    ExtraDark = 1,
    Light = 2,
}

trait Val: Sized {
    fn parse(s: Option<&str>, d: Self) -> Self;
    fn show(&self) -> String;
}
impl Val for bool {
    fn parse(s: Option<&str>, d: Self) -> Self {
        s.and_then(|v| v.parse::<i32>().ok()).map(|v| v != 0).unwrap_or(d)
    }
    fn show(&self) -> String {
        (*self as i32).to_string()
    }
}
impl Val for i32 {
    fn parse(s: Option<&str>, d: Self) -> Self {
        s.and_then(|v| v.parse().ok()).unwrap_or(d)
    }
    fn show(&self) -> String {
        self.to_string()
    }
}
impl Val for String {
    fn parse(s: Option<&str>, d: Self) -> Self {
        s.map(|v| v.to_string()).unwrap_or(d)
    }
    fn show(&self) -> String {
        self.clone()
    }
}
impl Val for AnimMode {
    fn parse(s: Option<&str>, d: Self) -> Self {
        match s.and_then(|v| v.parse::<i32>().ok()) {
            Some(0) => AnimMode::Off,
            Some(1) => AnimMode::Spring,
            Some(2) => AnimMode::Quad,
            Some(3) => AnimMode::Linear,
            _ => d,
        }
    }
    fn show(&self) -> String {
        (*self as i32).to_string()
    }
}
impl Val for ThemeMode {
    fn parse(s: Option<&str>, d: Self) -> Self {
        match s.and_then(|v| v.parse::<i32>().ok()) {
            Some(0) => ThemeMode::Dark,
            Some(1) => ThemeMode::ExtraDark,
            Some(2) => ThemeMode::Light,
            _ => d,
        }
    }
    fn show(&self) -> String {
        (*self as i32).to_string()
    }
}

macro_rules! settings {
    ($($name:ident : $ty:ty = $def:expr),* $(,)?) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct Settings { $(pub $name: $ty),* }
        impl Default for Settings {
            fn default() -> Self { Settings { $($name: $def.into()),* } }
        }
        impl Settings {
            fn from_kv(kv: &Kv) -> Settings {
                let d = Settings::default();
                Settings { $($name: Val::parse(kv.get(stringify!($name)), d.$name)),* }
            }
            fn to_kv(&self) -> Kv {
                let mut kv = Kv::default();
                $(kv.set(stringify!($name), Val::show(&self.$name));)*
                kv
            }
        }
    };
}

settings! {
    lang: String = "en",
    // look
    wallpaper: String = "pills",
    variant: String = "expressive",
    palette: String = "", // a named theme (palettes.rs); "" = colors from the wallpaper
    mode: ThemeMode = ThemeMode::Dark,
    contrast: i32 = 0,
    font: String = "",
    icon_style: String = "art",
    icon_shape: String = "rounded",
    live_wall: String = "",
    corners: i32 = 50, // 0 square .. 50 default .. 100 twice as round
    corners_btn: i32 = 50, // buttons, chips, keys
    corners_art: i32 = 50, // game art, covers, icons
    surf_opacity: i32 = 100, // cards, rows and tiles: 100 as designed
    row_shadow: bool = true, // the shadow under the game row on the home screen
    quick_sliders: String = "wide", // wide, half (1 high, 2 wide), tall (2 high, 1 wide)
    pride_logo: String = "",
    pride_unlocked: bool = false,
    // music
    m_eq: String = "flat",           // preset id (audio::EQ_PRESETS)
    m_bands: String = "0,0,0,0,0",   // custom EQ, dB x10
    m_width: i32 = 100,              // stereo width %
    m_bitperfect: bool = false,      // never touch the samples
    m_usb: bool = true,              // play through a USB DAC when one is plugged in
    m_shuffle: bool = false,
    m_repeat: i32 = 0,               // 0 off, 1 all, 2 one
    m_vis: String = "bars",          // "", bars, wave, ring
    m_lyrics: bool = true,
    // glass (0..100); prerendered, so they cost nothing per frame
    glass: bool = true,
    g_blur: i32 = 60,
    g_opacity: i32 = 55,
    g_contrast: i32 = 50,
    g_saturation: i32 = 60,
    g_brightness: i32 = 50,
    g_refraction: i32 = 25,
    g_aberration: i32 = 10,
    g_thickness: i32 = 35,
    g_rim: i32 = 0,
    g_noise: i32 = 0,
    // motion
    anim: AnimMode = AnimMode::Spring,
    anim_speed: i32 = 100,
    motion_blur: bool = false,
    motion_blur_amt: i32 = 50,
    // home screen
    home_layout: String = "row",
    sort: String = "recent",
    fav_first: bool = true,
    emu_filter: String = "none", // none, lcd, crt, smooth
    emu_motion: String = "off", // off, light, medium, strong
    emu_palette: String = "theme", // DMG colors: theme, classic, gray
    home_bg_art: bool = false,
    show_desc: bool = true,
    show_genre: bool = true,
    show_last: bool = true,
    show_buttons: bool = true,
    show_hints: bool = true,
    // status bar
    clock_pos: i32 = 0,
    music_pos: i32 = 2, // the note while music plays: 0 left, 1 center, 2 right
    net_pos: i32 = 2,   // Wi-Fi and Bluetooth
    battery_pos: i32 = 2,
    battery_style: i32 = 0,
    clock24: bool = true,
    // power
    low_battery: i32 = 15,
    cpu: String = "balanced",
    saver: bool = false,             // battery saver: a much simpler UI (see `effective`)
    sleep_min: i32 = 5,
    dim_sec: i32 = 45,
    game_sleep_min: i32 = 15,
    lid_sleep: bool = true,
    screensaver: bool = true,
    pet: bool = true, // Leafcia
    lock: bool = false,
    lock_hash: String = "",
    lock_len: i32 = 0,
    ingame_menu: bool = true,
    port_exit: bool = false, // Select+Start still closes ports (gptokeyb), menu or not
    // devices
    wifi: bool = false,
    bt: bool = false,
    sounds: bool = true,
    swap_ab: bool = false,
    cfg_ver: i32 = 0,
}

static SETTINGS: LazyLock<RwLock<Settings>> = LazyLock::new(|| RwLock::new(Settings::default()));

/// The settings as the UI uses them: with the battery saver on, everything
/// that costs power is off (what's stored stays as chosen, for when it's off).
pub fn settings() -> Settings {
    SETTINGS.read().unwrap().clone().effective()
}

impl Settings {
    pub fn effective(mut self) -> Settings {
        if self.saver {
            self.anim = AnimMode::Off;
            self.live_wall = String::new();
            self.glass = false;
            self.motion_blur = false;
            self.m_vis = String::new();
            self.home_bg_art = false;
            self.row_shadow = false;
            self.icon_shape = "rounded".into();
            self.cpu = "save".into();
            self.surf_opacity = 100;
        }
        self
    }
}

pub fn load_settings() {
    let kv = Kv::load(&paths().cfg.join("settings.txt"));
    let mut s = Settings::from_kv(&kv);
    // settings written by older versions
    if kv.get("battery_style").is_none() && kv.get("battery_pct") == Some("0") {
        s.battery_style = 1;
    }
    if kv.get("sort").is_none() && kv.get("sort_alpha") == Some("1") {
        s.sort = "alpha".into();
    }
    if kv.get("lang").is_none() && kv.get("wallpaper").is_some() {
        s.lang = "pl".into(); // installed before languages existed: it was Polish
    }
    // v2: no glass rim unless asked for (it used to be on by default)
    if s.cfg_ver < 2 {
        s.g_rim = 0;
        s.cfg_ver = 2;
    }
    *SETTINGS.write().unwrap() = s;
}

pub fn update_settings(f: impl FnOnce(&mut Settings)) {
    let s = {
        let mut g = SETTINGS.write().unwrap();
        f(&mut g);
        g.clone()
    };
    let _ = s.to_kv().save(&paths().cfg.join("settings.txt"));
    // tell the daemon to re-read settings
    crate::daemon::request(libc::SIGUSR2);
}

/// Localized name of a color style.
pub fn variant_name(id: &str) -> &'static str {
    VARIANTS.iter().find(|v| v.0 == id).map(|v| crate::i18n::tr(v.1)).unwrap_or("")
}

impl Theme {
    /// Base color for scrims and fades: black on dark themes, the surface on light ones.
    pub fn scrim_base(&self) -> u32 {
        if self.dark {
            0xFF000000
        } else {
            self.surface
        }
    }
}
