//! Settings: a main list of categories and subpages, all drawn by one list
//! engine. The big title scrolls together with the list; icons sit in round
//! tonal circles; sliders are rows of their own.
use super::{Act, App, Bd, Choice, Dialog, Page, Screen, CPU_OPTS};
use crate::folders::{self, Folder};
use crate::gfx::{alpha, radii, rect, Rect, Surface};
use crate::icons as ic;
use crate::input::Key;
use crate::text::{self, Face};
use crate::theme::{AnimMode, Settings, ThemeMode};
use crate::widgets as w;
use crate::{hw, H, W};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Id {
    // main
    Go(Page),
    PowerMenu,
    // network
    Wifi,
    WifiNetworks,
    Bt,
    BtDevices,
    // appearance
    Wallpaper,
    Colors,
    Mode,
    Contrast,
    Font,
    Corners,
    CornersBtn,
    CornersArt,
    SurfOpacity,
    Logo,
    GlassPage,
    // glass
    GlassPreview,
    Glass,
    GBlur,
    GOpacity,
    GContrast,
    GSaturation,
    GBrightness,
    GRefraction,
    GAberration,
    GThickness,
    GRim,
    GNoise,
    GReset,
    // home screen
    Layout,
    Sort,
    IconStyle,
    FavFirst,
    PortExit,
    Screensaver,
    PetOn,
    LockScreen,
    EmuFilter,
    EmuMotion,
    EmuPalette,
    Saver,
    IconShape,
    HomeBg,
    ShowDesc,
    ShowGenre,
    ShowLast,
    ShowButtons,
    ShowHints,
    RowShadow,
    QuickSliders,
    // status bar
    ClockPos,
    MusicPos,
    NetPos,
    Clock24,
    BatteryPos,
    BatteryStyle,
    // motion
    Anim,
    AnimSpeed,
    MotionBlur,
    MotionBlurAmt,
    LiveWall,
    // power
    Cpu,
    Dim,
    Sleep,
    GameSleep,
    Lid,
    LowBattery,
    // games
    AddGames,
    Install,
    Import,
    IngameMenu,
    // system
    Language,
    Sounds,
    SwapAB,
    Folders,
    BootLogo,
    BootRestore,
    Info,
    // music
    MOutput,
    MUsb,
    MBitperfect,
    MEq,
    MBand(u8),
    MWidth,
    MShuffle,
    MRepeat,
    MVis,
    MLyrics,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Row {
    Header(&'static str),
    Item(Id),
}

pub enum Val {
    None,
    Toggle(bool),
    Text(String),
    Nav(String),
    Slider(f32, String),
    Sub(String),
}

const DIM_OPTS: [i32; 6] = [0, 15, 30, 45, 60, 120];
const SLEEP_OPTS: [i32; 6] = [0, 1, 2, 5, 10, 15];
const GSLEEP_OPTS: [i32; 5] = [0, 5, 10, 15, 30];
const SPEED_OPTS: [i32; 7] = [50, 75, 100, 125, 150, 200, 300];
const LOWBAT_OPTS: [i32; 3] = [10, 15, 20];
pub const LAYOUTS: [&str; 9] = ["row", "row_bottom", "carousel", "orbit", "coverflow", "stack", "bubbles", "grid", "list"];
pub const SORTS: [&str; 5] = ["recent", "alpha", "plays", "playtime", "added"];
pub const LIVE: [&str; 14] = ["", "shapes", "rain", "snow", "dots", "sway", "fireflies", "bubbles", "stars", "aurora", "petals", "xmb", "xmb_classic", "glass"];
const ICON_STYLES: [&str; 4] = ["art", "tinted", "mono", "themed"];
const EMU_FILTERS: [&str; 4] = ["none", "lcd", "crt", "smooth"];
const EMU_MOTION: [&str; 4] = ["off", "light", "medium", "strong"];
const EMU_PALETTES: [&str; 3] = ["theme", "classic", "gray"];
const ICON_SHAPES: [&str; 8] = ["rounded", "circle", "squircle", "cookie", "cookie4", "clover", "sunny", "flower"];

const ROW_H: i32 = 60;
const MAIN_H: i32 = 70;
const SLIDER_H: i32 = 86;
const PREVIEW_H: i32 = 128;
const GAP: i32 = 3;
const TOP: i32 = 126;

pub fn anim_name(a: AnimMode) -> &'static str {
    match a {
        AnimMode::Off => t!("anim.off"),
        AnimMode::Spring => t!("anim.spring"),
        AnimMode::Quad => t!("anim.smooth"),
        AnimMode::Linear => t!("anim.linear"),
    }
}

fn mins(m: i32) -> String {
    if m == 0 {
        t!("common.never").to_string()
    } else {
        t!("time.min", m)
    }
}

fn secs(s: i32) -> String {
    if s == 0 {
        t!("common.never").to_string()
    } else if s < 60 {
        t!("time.sec", s)
    } else {
        t!("time.min", s / 60)
    }
}

fn pos_name(p: i32) -> &'static str {
    match p {
        0 => t!("pos.left"),
        1 => t!("pos.center"),
        _ => t!("pos.right"),
    }
}

fn cyc<T: PartialEq + Copy>(opts: &[T], cur: T, d: i32) -> T {
    let i = opts.iter().position(|o| *o == cur).unwrap_or(0) as i32;
    opts[((i + d).rem_euclid(opts.len() as i32)) as usize]
}

fn cyc_s(opts: &[&str], cur: &str, d: i32) -> String {
    let i = opts.iter().position(|o| *o == cur).unwrap_or(0) as i32;
    opts[((i + d).rem_euclid(opts.len() as i32)) as usize].to_string()
}

fn title(p: Page) -> &'static str {
    match p {
        Page::Main => t!("settings.title"),
        Page::Network => t!("settings.network"),
        Page::Appearance => t!("settings.appearance"),
        Page::Glass => t!("settings.glass"),
        Page::HomeScreen => t!("settings.home"),
        Page::StatusBar => t!("settings.status"),
        Page::Motion => t!("settings.motion"),
        Page::Power => t!("settings.power"),
        Page::Games => t!("settings.games"),
        Page::System => t!("settings.system"),
        Page::Music => t!("settings.music"),
    }
}

pub fn rows(p: Page, st: &Settings) -> Vec<Row> {
    use Id::*;
    use Row::{Header as H_, Item as I};
    match p {
        Page::Main => vec![
            I(Go(Page::Network)),
            I(Go(Page::Appearance)),
            I(Go(Page::HomeScreen)),
            I(Go(Page::StatusBar)),
            I(Go(Page::Motion)),
            I(Go(Page::Power)),
            I(Go(Page::Games)),
            I(Go(Page::Music)),
            I(Go(Page::System)),
            I(PowerMenu),
        ],
        Page::Network => vec![H_("section.wifi"), I(Wifi), I(WifiNetworks), H_("section.bluetooth"), I(Bt), I(BtDevices)],
        Page::Appearance => {
            let mut v = vec![H_("section.style"), I(Wallpaper), I(Colors), I(Mode), I(Contrast), I(Corners), I(CornersBtn), I(CornersArt), I(SurfOpacity), H_("section.text"), I(Font), H_("section.effects"), I(GlassPage)];
            if st.pride_unlocked {
                v.insert(6, I(Logo));
            }
            v
        }
        Page::Glass => vec![
            I(GlassPreview),
            I(Glass),
            H_("section.backdrop"),
            I(GBlur),
            I(GContrast),
            I(GSaturation),
            I(GBrightness),
            H_("section.material"),
            I(GOpacity),
            I(GRefraction),
            I(GAberration),
            I(GThickness),
            I(GRim),
            I(GNoise),
            H_("section.reset"),
            I(GReset),
        ],
        Page::HomeScreen => {
            let mut v = vec![H_("section.layout"), I(Layout), I(Sort), I(FavFirst), I(IconStyle), I(IconShape), I(HomeBg), H_("section.show"), I(ShowDesc), I(ShowGenre), I(ShowLast), I(ShowButtons), I(ShowHints)];
            if st.home_layout.starts_with("row") || st.home_layout.starts_with("shelf") {
                v.push(I(RowShadow));
            }
            v.extend([H_("section.quick"), I(QuickSliders)]);
            v
        }
        Page::StatusBar => vec![H_("section.clock"), I(ClockPos), I(Clock24), H_("section.icons"), I(MusicPos), I(NetPos), H_("section.battery"), I(BatteryPos), I(BatteryStyle)],
        Page::Motion => {
            let mut v = vec![H_("section.animations"), I(Anim), I(AnimSpeed), H_("section.experimental"), I(LiveWall), I(MotionBlur)];
            if st.motion_blur {
                v.push(I(MotionBlurAmt));
            }
            v
        }
        Page::Power => vec![H_("section.performance"), I(Cpu), H_("section.sleep"), I(Dim), I(Sleep), I(GameSleep), I(Lid), H_("section.battery"), I(LowBattery)],
        Page::Games => vec![H_("section.library"), I(AddGames), I(Install), I(Import), H_("section.playing"), I(IngameMenu), I(PortExit), H_("section.emulator"), I(EmuFilter), I(EmuMotion), I(EmuPalette)],
        Page::System => {
            let mut v = vec![I(Language), I(Saver), I(Sounds), I(SwapAB), I(Folders), H_("section.screen"), I(Screensaver), I(LockScreen), H_("pet.name"), I(PetOn), H_("section.boot"), I(BootLogo)];
            if crate::util::paths().sys.join("data/bootlogo/boot-original.img").exists() {
                v.push(I(BootRestore));
            }
            v.extend([H_("section.about"), I(Info)]);
            v
        }
        Page::Music => vec![
            H_("section.output"),
            I(MOutput),
            I(MUsb),
            I(MBitperfect),
            H_("section.eq"),
            I(MEq),
            I(MBand(0)),
            I(MBand(1)),
            I(MBand(2)),
            I(MBand(3)),
            I(MBand(4)),
            H_("section.sound"),
            I(MWidth),
            H_("section.playback"),
            I(MShuffle),
            I(MRepeat),
            I(MVis),
            I(MLyrics),
        ],
    }
}

fn label(id: Id) -> &'static str {
    use Id::*;
    match id {
        Go(p) => title(p),
        PowerMenu => t!("power.title"),
        Wifi => t!("wifi.title"),
        WifiNetworks => t!("wifi.networks"),
        Bt => t!("bt.title"),
        BtDevices => t!("bt.devices"),
        Wallpaper => t!("set.wallpaper"),
        Colors => t!("set.colors"),
        Mode => t!("set.mode"),
        Contrast => t!("set.contrast"),
        Font => t!("set.font"),
        Corners => t!("set.corners"),
        Logo => t!("set.logo"),
        GlassPage => t!("settings.glass"),
        GlassPreview => "",
        Glass => t!("set.glass"),
        GBlur => t!("glass.blur"),
        GOpacity => t!("glass.opacity"),
        GContrast => t!("glass.contrast"),
        GSaturation => t!("glass.saturation"),
        GBrightness => t!("glass.brightness"),
        GRefraction => t!("glass.refraction"),
        GAberration => t!("glass.aberration"),
        GThickness => t!("glass.thickness"),
        GRim => t!("glass.rim"),
        GNoise => t!("glass.noise"),
        GReset => t!("glass.reset"),
        Layout => t!("set.layout"),
        Sort => t!("set.sort"),
        IconStyle => t!("set.icons"),
        FavFirst => t!("set.fav_first"),
        PortExit => t!("set.port_exit"),
        Screensaver => t!("set.screensaver"),
        PetOn => t!("set.pet"),
        LockScreen => t!("set.lock"),
        EmuFilter => t!("set.emu_filter"),
        EmuMotion => t!("set.emu_motion"),
        EmuPalette => t!("set.emu_palette"),
        Saver => t!("set.saver"),
        IconShape => t!("set.icon_shape"),
        HomeBg => t!("set.home_bg"),
        ShowDesc => t!("set.show_desc"),
        ShowGenre => t!("set.show_genre"),
        ShowLast => t!("set.show_last"),
        ShowButtons => t!("set.show_buttons"),
        ShowHints => t!("set.show_hints"),
        ClockPos => t!("set.clock_pos"),
        Clock24 => t!("set.clock24"),
        BatteryPos => t!("set.battery_pos"),
        BatteryStyle => t!("set.battery_style"),
        Anim => t!("set.anim"),
        AnimSpeed => t!("set.anim_speed"),
        MotionBlur => t!("set.motion_blur"),
        BootLogo => t!("set.bootlogo"),
        BootRestore => t!("set.bootlogo_restore"),
        MotionBlurAmt => t!("set.motion_blur_amt"),
        CornersBtn => t!("set.corners_btn"),
        CornersArt => t!("set.corners_art"),
        SurfOpacity => t!("set.surf_opacity"),
        RowShadow => t!("set.row_shadow"),
        QuickSliders => t!("set.quick_sliders"),
        MusicPos => t!("set.music_pos"),
        NetPos => t!("set.net_pos"),
        LiveWall => t!("set.live_wall"),
        Cpu => t!("set.cpu"),
        Dim => t!("set.dim"),
        Sleep => t!("set.sleep"),
        GameSleep => t!("set.game_sleep"),
        Lid => t!("set.lid"),
        LowBattery => t!("set.low_battery"),
        AddGames => t!("add.title"),
        Install => t!("set.install"),
        Import => t!("import.row"),
        IngameMenu => t!("set.ingame_menu"),
        Language => t!("set.language"),
        Sounds => t!("set.sounds"),
        SwapAB => t!("set.swap_ab"),
        MOutput => t!("music.output"),
        MUsb => t!("music.usb"),
        MBitperfect => t!("music.bitperfect_set"),
        MEq => t!("music.eq"),
        MBand(i) => super::music::BANDS[i as usize],
        MWidth => t!("music.width"),
        MShuffle => t!("music.smart_shuffle"),
        MRepeat => t!("music.repeat"),
        MVis => t!("music.visualizer"),
        MLyrics => t!("music.lyrics_set"),
        Folders => t!("set.folders"),
        Info => t!("info.title"),
    }
}

fn icon(id: Id) -> char {
    use Id::*;
    match id {
        Go(Page::Network) => ic::WIFI,
        Go(Page::Appearance) => ic::PALETTE,
        Go(Page::HomeScreen) => ic::HOME,
        Go(Page::StatusBar) => ic::BATTERY_ANDROID_FULL,
        Go(Page::Motion) => ic::ANIMATION,
        Go(Page::Power) => ic::BOLT,
        Go(Page::Games) => ic::SPORTS_ESPORTS,
        Go(Page::System) => ic::INFO,
        Go(Page::Music) => ic::LIBRARY_MUSIC,
        Go(_) => ic::SETTINGS,
        PowerMenu => ic::POWER_SETTINGS_NEW,
        Wifi => ic::WIFI,
        WifiNetworks => ic::SIGNAL_WIFI_4_BAR,
        Bt => ic::BLUETOOTH,
        BtDevices => ic::HEADPHONES,
        Wallpaper => ic::WALLPAPER,
        Colors => ic::COLORS,
        Mode => ic::DARK_MODE,
        Contrast => ic::CONTRAST,
        Font => ic::FONT_DOWNLOAD,
        Corners => ic::ROUNDED_CORNER,
        Logo => ic::SPA,
        GlassPage | Glass | GlassPreview => ic::BLUR_ON,
        GBlur => ic::LENS_BLUR,
        GOpacity => ic::OPACITY,
        GContrast => ic::CONTRAST,
        GSaturation => ic::WATER_DROP,
        GBrightness => ic::BRIGHTNESS_6,
        GRefraction => ic::WAVES,
        GAberration => ic::GRADIENT,
        GThickness => ic::LAYERS,
        GRim => ic::FLARE,
        GNoise => ic::GRAIN,
        GReset => ic::RESTART_ALT,
        Layout => ic::DASHBOARD,
        Sort => ic::SORT,
        IconStyle => ic::APPS,
        FavFirst => ic::FAVORITE,
        PortExit => ic::LOGOUT,
        Screensaver => ic::SCHEDULE,
        PetOn => ic::PETS,
        LockScreen => ic::PIN,
        EmuFilter => ic::GRID_ON,
        EmuMotion => ic::BLUR_ON,
        EmuPalette => ic::CATEGORY,
        Saver => ic::ECO,
        IconShape => ic::CATEGORY,
        HomeBg => ic::IMAGE,
        ShowDesc => ic::DESCRIPTION,
        ShowGenre => ic::SELL,
        ShowLast => ic::HISTORY,
        ShowButtons => ic::PLAY_CIRCLE,
        ShowHints => ic::GAMEPAD,
        ClockPos => ic::SCHEDULE,
        Clock24 => ic::TIMER,
        BatteryPos => ic::SWAP_HORIZ,
        BatteryStyle => ic::PERCENT,
        Anim => ic::ANIMATION,
        AnimSpeed => ic::SLOW_MOTION_VIDEO,
        MotionBlur => ic::MOTION_PHOTOS_ON,
        BootLogo => ic::AUTO_AWESOME,
        BootRestore => ic::RESTART_ALT,
        MotionBlurAmt => ic::BLUR_ON,
        CornersBtn => ic::ROUNDED_CORNER,
        CornersArt => ic::IMAGE,
        SurfOpacity => ic::OPACITY,
        RowShadow => ic::GRADIENT,
        QuickSliders => ic::TUNE,
        MusicPos => ic::MUSIC_NOTE,
        NetPos => ic::WIFI,
        LiveWall => ic::AUTO_AWESOME,
        Cpu => ic::SPEED,
        Dim => ic::BRIGHTNESS_LOW,
        Sleep => ic::BEDTIME,
        GameSleep => ic::VIDEOGAME_ASSET,
        Lid => ic::DEVICES_FOLD,
        LowBattery => ic::BATTERY_ALERT,
        AddGames => ic::DOWNLOAD,
        Install => ic::INVENTORY_2,
        Import => ic::HISTORY,
        IngameMenu => ic::STADIA_CONTROLLER,
        Language => ic::LANGUAGE,
        Sounds => ic::VOLUME_UP,
        SwapAB => ic::SWAP_HORIZ,
        MOutput => ic::SPEAKER,
        MUsb => ic::HEADPHONES,
        MBitperfect => ic::AUTO_AWESOME,
        MEq => ic::EQUALIZER,
        MBand(_) => ic::TUNE,
        MWidth => ic::WAVES,
        MShuffle => ic::SHUFFLE,
        MRepeat => ic::REPEAT,
        MVis => ic::BAR_CHART,
        MLyrics => ic::LYRICS,
        Folders => ic::FOLDER,
        Info => ic::INFO,
    }
}

fn slider_of(st: &Settings, id: Id) -> Option<i32> {
    use Id::*;
    Some(match id {
        GBlur => st.g_blur,
        GOpacity => st.g_opacity,
        GContrast => st.g_contrast,
        GSaturation => st.g_saturation,
        GBrightness => st.g_brightness,
        GRefraction => st.g_refraction,
        GAberration => st.g_aberration,
        GThickness => st.g_thickness,
        GRim => st.g_rim,
        GNoise => st.g_noise,
        Corners => st.corners,
        CornersBtn => st.corners_btn,
        CornersArt => st.corners_art,
        SurfOpacity => st.surf_opacity,
        MotionBlurAmt => st.motion_blur_amt,
        MBand(i) => ((super::music::eq_bands(st)[i as usize] + 12.0) / 24.0 * 100.0).round() as i32,
        MWidth => st.m_width / 2,
        _ => return None,
    })
}

fn slider_set(s: &mut Settings, id: Id, v: i32) {
    use Id::*;
    let v = v.clamp(0, 100);
    match id {
        GBlur => s.g_blur = v,
        GOpacity => s.g_opacity = v,
        GContrast => s.g_contrast = v,
        GSaturation => s.g_saturation = v,
        GBrightness => s.g_brightness = v,
        GRefraction => s.g_refraction = v,
        GAberration => s.g_aberration = v,
        GThickness => s.g_thickness = v,
        GRim => s.g_rim = v,
        GNoise => s.g_noise = v,
        Corners => s.corners = v,
        CornersBtn => s.corners_btn = v,
        CornersArt => s.corners_art = v,
        SurfOpacity => s.surf_opacity = v.max(10),
        MotionBlurAmt => s.motion_blur_amt = v.max(5),
        _ => {}
    }
}

/// Rows that only tell something (no arrows, nothing to change).
fn info_only(id: Id) -> bool {
    matches!(id, Id::MOutput | Id::Install | Id::Import)
}

/// Sliders whose 50 means "unchanged".
fn centered(id: Id) -> bool {
    matches!(id, Id::GContrast | Id::GSaturation | Id::GBrightness | Id::MBand(_) | Id::MWidth)
}

fn height(id: Id) -> i32 {
    match id {
        Id::Go(_) | Id::PowerMenu => MAIN_H,
        Id::GlassPreview => PREVIEW_H,
        _ if slider_of(&Settings::default(), id).is_some() => SLIDER_H,
        _ => ROW_H,
    }
}

pub fn first_item(app: &App, p: Page) -> usize {
    rows(p, &app.st).iter().position(|r| matches!(r, Row::Item(id) if *id != Id::GlassPreview)).unwrap_or(0)
}

impl App {
    fn value(&self, id: Id) -> Val {
        use Id::*;
        let st = &self.st;
        let onoff = |b: bool| Val::Toggle(b);
        match id {
            Go(Page::Network) => Val::Sub(t!("sum.network").into()),
            Go(Page::Appearance) => Val::Sub(t!("sum.appearance").into()),
            Go(Page::HomeScreen) => Val::Sub(t!("sum.home").into()),
            Go(Page::StatusBar) => Val::Sub(t!("sum.status").into()),
            Go(Page::Motion) => Val::Sub(t!("sum.motion").into()),
            Go(Page::Power) => Val::Sub(t!("sum.power").into()),
            Go(Page::Games) => Val::Sub(crate::i18n::plural("sum.games", self.games.len() as i64)),
            Go(Page::System) => Val::Sub(t!("sum.system").into()),
            Go(Page::Music) => Val::Sub(t!("sum.music").into()),
            Go(_) => Val::Nav(String::new()),
            PowerMenu => Val::Sub(t!("sum.power_menu").into()),
            Wifi => onoff(self.net.wifi_on()),
            WifiNetworks => Val::Nav(if self.net.wifi_on() { self.net.wifi_ssid().unwrap_or_default() } else { t!("common.off").into() }),
            Bt => onoff(self.net.bt_on()),
            BtDevices => Val::Nav(if self.net.bt_on() { self.net.bt_connected_name().unwrap_or_default() } else { t!("common.off").into() }),
            Wallpaper => Val::Nav(crate::walls::list().into_iter().find(|w| w.id == st.wallpaper).map(|w| w.name).unwrap_or_default()),
            Colors => Val::Nav(match crate::palettes::get(&st.palette) {
                Some(p) => p.name.into(),
                None => crate::theme::variant_name(&st.variant).into(),
            }),
            Logo => Val::Text(crate::palettes::FLAGS.iter().find(|f| f.0 == st.pride_logo).map(|f| f.1.to_string()).unwrap_or_else(|| t!("logo.leaf").into())),
            Mode => Val::Text(
                match st.mode {
                    ThemeMode::Dark => t!("mode.dark"),
                    ThemeMode::ExtraDark => t!("mode.extra_dark"),
                    ThemeMode::Light => t!("mode.light"),
                }
                .into(),
            ),
            Contrast => Val::Text(
                match st.contrast {
                    0 => t!("contrast.standard"),
                    1 => t!("contrast.medium"),
                    _ => t!("contrast.high"),
                }
                .into(),
            ),
            Font => Val::Nav(crate::fonts::name(&st.font)),
            GlassPage => Val::Nav(if st.glass { t!("common.on").into() } else { t!("common.off").into() }),
            GlassPreview => Val::None,
            Glass => onoff(st.glass),
            GReset => Val::None,
            Layout => Val::Text(t!(&format!("layout.{}", st.home_layout)).into()),
            Sort => Val::Text(t!(&format!("sort.{}", st.sort)).into()),
            IconStyle => Val::Text(t!(&format!("icons.{}", st.icon_style)).into()),
            HomeBg => onoff(st.home_bg_art),
            ShowDesc => onoff(st.show_desc),
            FavFirst => onoff(st.fav_first),
            PortExit => onoff(st.port_exit || !st.ingame_menu),
            Screensaver => onoff(st.screensaver),
            PetOn => onoff(st.pet),
            LockScreen => onoff(st.lock),
            EmuFilter => Val::Text(t!(&format!("emu.filter.{}", st.emu_filter)).into()),
            EmuMotion => Val::Text(t!(&format!("emu.motion.{}", st.emu_motion)).into()),
            EmuPalette => Val::Text(t!(&format!("emu.palette.{}", st.emu_palette)).into()),
            Saver => onoff(st.saver),
            IconShape => Val::Text(t!(&format!("shape.{}", st.icon_shape)).into()),
            ShowGenre => onoff(st.show_genre),
            ShowLast => onoff(st.show_last),
            ShowButtons => onoff(st.show_buttons),
            ShowHints => onoff(st.show_hints),
            ClockPos => Val::Text(pos_name(st.clock_pos).into()),
            Clock24 => onoff(st.clock24),
            BatteryPos => Val::Text(pos_name(st.battery_pos).into()),
            BatteryStyle => Val::Text(
                match st.battery_style {
                    0 => t!("battery.style.both"),
                    1 => t!("battery.style.icon"),
                    _ => t!("battery.style.percent"),
                }
                .into(),
            ),
            Anim => Val::Text(anim_name(st.anim).into()),
            AnimSpeed => Val::Text(fmt_speed(st.anim_speed)),
            MotionBlur => onoff(st.motion_blur),
            RowShadow => onoff(st.row_shadow),
            QuickSliders => Val::Text(t!(&format!("quick.sliders.{}", st.quick_sliders)).into()),
            MusicPos => Val::Text(pos_name(st.music_pos).into()),
            NetPos => Val::Text(pos_name(st.net_pos).into()),
            LiveWall => Val::Text(t!(&format!("live.{}", if st.live_wall.is_empty() { "off" } else { &st.live_wall })).into()),
            Cpu => Val::Text(t!(CPU_OPTS.iter().find(|c| c.0 == st.cpu).map(|c| c.1).unwrap_or("cpu.balanced")).into()),
            Dim => Val::Text(secs(st.dim_sec)),
            Sleep => Val::Text(mins(st.sleep_min)),
            GameSleep => Val::Text(mins(st.game_sleep_min)),
            Lid => onoff(st.lid_sleep),
            LowBattery => Val::Text(format!("{}%", st.low_battery)),
            AddGames => Val::Nav(String::new()),
            Import => Val::Text(if self.import_n > 0 { crate::i18n::plural("import.found", self.import_n as i64) } else { t!("import.none").into() }),
            Install => Val::Text(if self.pending_n > 0 { crate::i18n::plural("install.pending", self.pending_n as i64) } else { t!("install.none").into() }),
            IngameMenu => onoff(st.ingame_menu),
            Language => Val::Nav(crate::i18n::languages().into_iter().find(|l| l.0 == st.lang).map(|l| l.1).unwrap_or_default()),
            Sounds => onoff(st.sounds),
            SwapAB => onoff(st.swap_ab),
            MOutput => Val::Text(match self.music.as_ref().map(|m| &m.status) {
                Some(s) if !s.out_name.is_empty() => s.out_name.clone(),
                _ => crate::audio::output_card(st.m_usb).map(|c| c.name).unwrap_or_default(),
            }),
            MUsb => onoff(st.m_usb),
            MBitperfect => onoff(st.m_bitperfect),
            MEq => Val::Text(t!(&format!("eq.{}", st.m_eq)).to_string()),
            MBand(i) => {
                let db = super::music::eq_bands(st)[i as usize];
                Val::Slider((db + 12.0) / 24.0, format!("{:+.1} dB", db))
            }
            MWidth => Val::Slider(st.m_width as f32 / 200.0, format!("{}%", st.m_width)),
            MShuffle => onoff(st.m_shuffle),
            MRepeat => Val::Text(t!(["music.repeat_off", "music.repeat_all", "music.repeat_one"][st.m_repeat.clamp(0, 2) as usize]).to_string()),
            MVis => Val::Text(t!(&format!("vis.{}", if st.m_vis.is_empty() { "off" } else { &st.m_vis })).to_string()),
            MLyrics => onoff(st.m_lyrics),
            Folders => Val::Nav(String::new()),
            BootLogo | BootRestore => Val::Nav(String::new()),
            Info => Val::Nav(format!("LeafyUI {}", env!("CARGO_PKG_VERSION"))),
            _ => match slider_of(st, id) {
                Some(v) if matches!(id, Corners | CornersBtn | CornersArt | MotionBlurAmt) => Val::Slider(v as f32 / 100.0, format!("{}%", v * 2)),
                Some(v) if id == SurfOpacity => Val::Slider(v as f32 / 100.0, format!("{v}%")),
                Some(v) if id == Corners => Val::Slider(v as f32 / 100.0, format!("{}%", v * 2)),
                Some(v) => Val::Slider(v as f32 / 100.0, if centered(id) { format!("{:+}", v - 50) } else { format!("{v}") }),
                None => Val::None,
            },
        }
    }

    pub(super) fn key_page(&mut self, p: Page, k: Key) {
        let rs = rows(p, &self.st);
        let sel = self.nav().sel;
        match k {
            Key::B => self.pop(),
            Key::Up | Key::Down | Key::L1 | Key::R1 => {
                let d: i32 = match k {
                    Key::Up => -1,
                    Key::Down => 1,
                    Key::L1 => -5,
                    _ => 5,
                };
                let mut i = sel as i32;
                let mut steps = d.abs();
                let mut last_ok = i;
                while steps > 0 {
                    i += d.signum();
                    if i < 0 || i >= rs.len() as i32 {
                        break;
                    }
                    if matches!(rs[i as usize], Row::Item(id) if id != Id::GlassPreview) {
                        last_ok = i;
                        steps -= 1;
                    }
                }
                let ns = last_ok as usize;
                if ns != sel {
                    self.nav().sel = ns;
                    self.sel_morph.snap(0.0);
                    self.sel_morph.to(1.0);
                    hw::play("nav");
                }
            }
            Key::Left | Key::Right | Key::A | Key::X => {
                let Some(Row::Item(id)) = rs.get(sel).copied() else { return };
                let d = if k == Key::Left { -1 } else { 1 };
                self.change(id, d, k == Key::A, k == Key::X);
            }
            _ => {}
        }
    }

    fn change(&mut self, id: Id, d: i32, activate: bool, alt: bool) {
        use Id::*;
        match id {
            MBand(i) if !activate => {
                let db = super::music::eq_bands(&self.st)[i as usize];
                let nd = (db + d as f32 * if alt { 0.5 } else { 1.0 }).clamp(-12.0, 12.0);
                if nd != db {
                    self.set_settings(|s| super::music::set_band(s, i as usize, nd));
                    hw::play("nav");
                }
                return;
            }
            MWidth if !activate => {
                let nv = (self.st.m_width + d * if alt { 5 } else { 10 }).clamp(0, 200);
                if nv != self.st.m_width {
                    self.set_settings(|s| s.m_width = nv);
                    hw::play("nav");
                }
                return;
            }
            _ => {}
        }
        if let Some(v) = slider_of(&self.st, id) {
            if activate {
                return;
            }
            let step = if alt { 1 } else { 5 };
            let nv = (v + d * step).clamp(0, 100);
            if nv != v {
                self.set_settings(|s| slider_set(s, id, nv));
                hw::play("nav");
            }
            return;
        }
        let nav_only = matches!(id, Go(_) | PowerMenu | WifiNetworks | BtDevices | Wallpaper | Colors | Font | GlassPage | AddGames | Install | Import | Language | Folders | Info | GReset);
        if nav_only && !activate {
            return;
        }
        match id {
            Go(p) => self.push(Screen::Page(p)),
            PowerMenu => self.power_dialog(),
            WifiNetworks => {
                if !self.net.wifi_on() {
                    self.set_settings(|s| s.wifi = true);
                    self.net.wifi_enable(true);
                }
                self.push(Screen::Wifi)
            }
            BtDevices => {
                if !self.net.bt_on() {
                    self.set_settings(|s| s.bt = true);
                    self.net.bt_enable(true);
                }
                self.push(Screen::Bluetooth)
            }
            Wallpaper => self.push(Screen::Wallpapers),
            Colors => self.push(Screen::Colors),
            Font => self.push(Screen::Choice(Choice::Font)),
            Language => self.push(Screen::Choice(Choice::Language)),
            GlassPage => self.push(Screen::Page(Page::Glass)),
            AddGames => self.push(Screen::AddGames),
            Info => self.push(Screen::Info),
            BootLogo | BootRestore => {
                let (pct, chg) = hw::battery();
                if pct < 40 && !chg {
                    hw::play("error");
                    self.toast(t!("bootlogo.battery").to_string());
                    return;
                }
                let apply = id == BootLogo;
                let (title, body, btn) = if apply {
                    (t!("bootlogo.title"), t!("bootlogo.body"), t!("bootlogo.write"))
                } else {
                    (t!("set.bootlogo_restore"), t!("bootlogo.restore_body"), t!("bootlogo.restore"))
                };
                let mut d = Dialog::new(title, body, vec![(t!("common.cancel").into(), Act::Close), (btn.into(), Act::BootLogo(apply))]);
                d.sel = 0; // Cancel first: this one writes to the console itself
                self.dialog = Some(d);
                self.open_dialog();
            }
            Folders => {
                let body = folders::ALL.iter().map(|f| format!("•  {}", folders::name(*f))).collect::<Vec<_>>().join("\n");
                self.dialog = Some(Dialog::new(t!("folders.title"), &t!("folders.body", body), vec![(t!("common.ok").into(), Act::Close)]));
                self.open_dialog();
            }
            Import => {
                if self.import_n == 0 {
                    hw::play("error");
                    self.toast(t!("import.none").to_string());
                } else {
                    let free = crate::importer::free_bytes() as f64 / 1e9;
                    let body = t!("import.body", crate::i18n::plural("import.n", self.import_n as i64), folders::name(Folder::Ports), format!("{free:.1} GB"));
                    self.dialog = Some(Dialog::new(t!("import.title"), &body, vec![(t!("common.cancel").into(), Act::Close), (t!("import.copy").into(), Act::Import)]));
                    self.open_dialog();
                }
            }
            Install => {
                if self.pending_n == 0 {
                    hw::play("error");
                    self.toast(t!("install.empty_folder", folders::name(Folder::Ports)));
                } else {
                    self.start_install();
                }
            }
            GReset => {
                self.dialog = Some(Dialog::new(t!("glass.reset"), t!("glass.reset_body"), vec![(t!("common.cancel").into(), Act::Close), (t!("common.reset").into(), Act::GlassReset)]));
                self.open_dialog();
            }
            Wifi => {
                let on = !self.net.wifi_on();
                self.set_settings(|s| s.wifi = on);
                self.net.wifi_enable(on);
            }
            Bt => {
                let on = !self.net.bt_on();
                self.set_settings(|s| s.bt = on);
                self.net.bt_enable(on);
            }
            Mode => self.set_settings(|s| s.mode = cyc(&[ThemeMode::Dark, ThemeMode::ExtraDark, ThemeMode::Light], s.mode, d)),
            Contrast => self.set_settings(|s| s.contrast = cyc(&[0, 1, 2], s.contrast, d)),
            Glass => self.set_settings(|s| s.glass = !s.glass),
            Layout => self.set_settings(|s| s.home_layout = cyc_s(&LAYOUTS, &s.home_layout, d)),
            Sort => self.set_settings(|s| s.sort = cyc_s(&SORTS, &s.sort, d)),
            IconStyle => self.set_settings(|s| s.icon_style = cyc_s(&ICON_STYLES, &s.icon_style, d)),
            HomeBg => self.set_settings(|s| s.home_bg_art = !s.home_bg_art),
            ShowDesc => self.set_settings(|s| s.show_desc = !s.show_desc),
            FavFirst => self.set_settings(|s| s.fav_first = !s.fav_first),
            PortExit => self.set_settings(|s| s.port_exit = !s.port_exit),
            Screensaver => self.set_settings(|s| s.screensaver = !s.screensaver),
            PetOn => self.set_settings(|s| s.pet = !s.pet),
            LockScreen => self.lock_setting(),
            EmuFilter => self.set_settings(|s| s.emu_filter = cyc_s(&EMU_FILTERS, &s.emu_filter, d)),
            EmuMotion => self.set_settings(|s| s.emu_motion = cyc_s(&EMU_MOTION, &s.emu_motion, d)),
            EmuPalette => self.set_settings(|s| s.emu_palette = cyc_s(&EMU_PALETTES, &s.emu_palette, d)),
            Saver => self.set_settings(|s| s.saver = !s.saver),
            IconShape => self.set_settings(|s| s.icon_shape = cyc_s(&ICON_SHAPES, &s.icon_shape, d)),
            ShowGenre => self.set_settings(|s| s.show_genre = !s.show_genre),
            ShowLast => self.set_settings(|s| s.show_last = !s.show_last),
            ShowButtons => self.set_settings(|s| s.show_buttons = !s.show_buttons),
            ShowHints => self.set_settings(|s| s.show_hints = !s.show_hints),
            ClockPos => self.set_settings(|s| s.clock_pos = cyc(&[0, 1, 2], s.clock_pos, d)),
            Clock24 => self.set_settings(|s| s.clock24 = !s.clock24),
            BatteryPos => self.set_settings(|s| s.battery_pos = cyc(&[0, 1, 2], s.battery_pos, d)),
            BatteryStyle => self.set_settings(|s| s.battery_style = cyc(&[0, 1, 2], s.battery_style, d)),
            Anim => self.set_settings(|s| s.anim = cyc(&[AnimMode::Off, AnimMode::Spring, AnimMode::Quad, AnimMode::Linear], s.anim, d)),
            AnimSpeed => self.set_settings(|s| s.anim_speed = cyc(&SPEED_OPTS, s.anim_speed, d)),
            MotionBlur => self.set_settings(|s| s.motion_blur = !s.motion_blur),
            RowShadow => self.set_settings(|s| s.row_shadow = !s.row_shadow),
            QuickSliders => self.set_settings(|s| s.quick_sliders = cyc_s(&["wide", "half", "tall"], &s.quick_sliders, d)),
            MusicPos => self.set_settings(|s| s.music_pos = cyc(&[0, 1, 2], s.music_pos, d)),
            NetPos => self.set_settings(|s| s.net_pos = cyc(&[0, 1, 2], s.net_pos, d)),
            LiveWall => self.set_settings(|s| s.live_wall = cyc_s(&LIVE, &s.live_wall, d)),
            Cpu => self.set_settings(|s| s.cpu = cyc_s(&CPU_OPTS.map(|c| c.0), &s.cpu, d)),
            Dim => self.set_settings(|s| s.dim_sec = cyc(&DIM_OPTS, s.dim_sec, d)),
            Sleep => self.set_settings(|s| s.sleep_min = cyc(&SLEEP_OPTS, s.sleep_min, d)),
            GameSleep => self.set_settings(|s| s.game_sleep_min = cyc(&GSLEEP_OPTS, s.game_sleep_min, d)),
            Lid => self.set_settings(|s| s.lid_sleep = !s.lid_sleep),
            Logo => self.set_settings(|s| {
                let mut ids: Vec<&str> = vec![""];
                ids.extend(crate::palettes::FLAGS.iter().map(|f| f.0));
                s.pride_logo = cyc_s(&ids, &s.pride_logo, d);
            }),
            LowBattery => self.set_settings(|s| s.low_battery = cyc(&LOWBAT_OPTS, s.low_battery, d)),
            IngameMenu => self.set_settings(|s| s.ingame_menu = !s.ingame_menu),
            Sounds => self.set_settings(|s| s.sounds = !s.sounds),
            SwapAB => self.set_settings(|s| s.swap_ab = !s.swap_ab),
            MUsb => self.set_settings(|s| s.m_usb = !s.m_usb),
            MBitperfect => self.set_settings(|s| s.m_bitperfect = !s.m_bitperfect),
            MEq => self.set_settings(|s| s.m_eq = cyc_s(&crate::audio::EQ_PRESETS.iter().map(|p| p.0).collect::<Vec<_>>(), &s.m_eq, d)),
            MShuffle => self.set_settings(|s| s.m_shuffle = !s.m_shuffle),
            MRepeat => self.set_settings(|s| s.m_repeat = (s.m_repeat + d + 3) % 3),
            MVis => self.set_settings(|s| s.m_vis = cyc_s(&["bars", "wave", "ring", ""], &s.m_vis, d)),
            MLyrics => self.set_settings(|s| s.m_lyrics = !s.m_lyrics),
            MOutput => return,
            _ => return,
        }
        if !nav_only {
            hw::play("select");
        }
    }

    /// Vertical layout of a page: y of each row (content coordinates) and
    /// (index in group, group size) for the rounded corners.
    fn layout_rows(&self, rs: &[Row]) -> (Vec<i32>, Vec<(usize, usize)>, i32) {
        let mut ys = Vec::with_capacity(rs.len());
        let mut grp = vec![(0usize, 0usize); rs.len()];
        let mut y = TOP;
        let mut start = 0usize;
        let mut k = 0usize;
        for (i, r) in rs.iter().enumerate() {
            match r {
                Row::Header(_) => {
                    for g in grp.iter_mut().take(i).skip(start) {
                        g.1 = k;
                    }
                    if i > 0 {
                        y += 14;
                    }
                    ys.push(y);
                    y += 34;
                    start = i + 1;
                    k = 0;
                }
                Row::Item(id) => {
                    ys.push(y);
                    grp[i].0 = k;
                    k += 1;
                    y += height(*id) + GAP;
                    if *id == Id::GlassPreview {
                        y += 10;
                        start = i + 1;
                        k = 0;
                    }
                }
            }
        }
        for g in grp.iter_mut().skip(start) {
            g.1 = k;
        }
        (ys, grp, y)
    }

    pub(super) fn draw_page(&mut self, fb: &mut Surface, p: Page) {
        self.page_bg(fb);
        let th = self.th.clone();
        let rs = rows(p, &self.st);
        let (ys, grp, total) = self.layout_rows(&rs);
        let sel = self.nav().sel.min(rs.len().saturating_sub(1));
        // keep the selection between the status bar and the hint bar
        let view_top = 56;
        let view_bot = if self.st.show_hints { H - 12 - w::HINT_H - 10 } else { H - 10 };
        let sel_h = match rs.get(sel) {
            Some(Row::Item(id)) => height(*id),
            _ => ROW_H,
        };
        // the header of a group comes along when scrolling up to its first item
        let sel_top = if sel > 0 && matches!(rs[sel - 1], Row::Header(_)) { ys[sel - 1] } else { ys[sel] };
        let sel_top = if first_item(self, p) == sel { 0 } else { sel_top };
        let mut target = self.nav().scroll.target();
        if (ys[sel] + sel_h) as f32 - target > view_bot as f32 {
            target = (ys[sel] + sel_h - view_bot) as f32;
        }
        if (sel_top as f32 - target) < view_top as f32 {
            target = (sel_top - view_top).max(0) as f32;
        }
        let max = (total + 16 - view_bot).max(0) as f32;
        target = target.clamp(0.0, max);
        if (target - self.nav().scroll.target()).abs() > 0.5 {
            self.nav().scroll.to(target);
        }
        let scroll = self.nav().scroll.v as i32;
        fb.set_clip(rect(0, 44, W, H - 44));
        // the big title is part of the content: it scrolls away with it
        text::draw_base(fb, Face::Display, 36, 30, 96 - scroll, title(p), th.on_surface, W - 60);
        for (i, r) in rs.iter().enumerate() {
            let y = ys[i] - scroll;
            let h = match r {
                Row::Item(id) => height(*id),
                _ => 34,
            };
            if y > H || y + h < 40 {
                continue;
            }
            match r {
                Row::Header(k) => {
                    text::draw_base(fb, Face::Label, 14, 40, y + 24, t!(k), th.primary, 0);
                }
                Row::Item(id) => {
                    let (k, n) = grp[i];
                    self.draw_setting_row(fb, rect(20, y, W - 40, h), *id, i == sel, k, n);
                }
            }
        }
        fb.reset_clip();
        // the status bar keeps its own strip; content fades out under it
        fb.copy_region(&self.page, rect(0, 0, W, 44));
        if scroll > 0 {
            let c = self.page_edge();
            fb.vgradient(rect(0, 44, W, 16), c, c & 0x00FFFFFF);
        }
        self.draw_status(fb);
        let mut hints: Vec<(&str, &str)> = vec![("A", t!("common.select")), ("B", t!("common.back"))];
        if let Some(Row::Item(id)) = rs.get(sel) {
            if slider_of(&self.st, *id).is_some() {
                hints = vec![("◀▶", t!("common.adjust")), ("X", t!("common.fine")), ("B", t!("common.back"))];
            } else if matches!(self.value(*id), Val::Text(_)) && !info_only(*id) {
                hints.insert(0, ("◀▶", t!("common.change")));
            }
        }
        self.draw_hints(fb, &hints, Bd::Page);
    }

    /// Average color of the page background's top strip (for fades).
    fn page_edge(&self) -> u32 {
        let s = &self.page;
        let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
        let mut n = 0u32;
        for x in (0..W).step_by(32) {
            let p = s.px[(46 * s.w + x) as usize];
            r += (p >> 16) & 255;
            g += (p >> 8) & 255;
            b += p & 255;
            n += 1;
        }
        0xFF000000 | ((r / n) << 16) | ((g / n) << 8) | (b / n)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_setting_row(&mut self, fb: &mut Surface, r: Rect, id: Id, selected: bool, k: usize, n: usize) {
        let th = self.th.clone();
        if id == Id::GlassPreview {
            return self.draw_glass_preview(fb, r);
        }
        let main = matches!(id, Id::Go(_) | Id::PowerMenu);
        let outer = if main { 28.0 } else { 24.0 };
        let mut rad = w::group_radii(k, n, outer, 6.0);
        if selected {
            let m = self.sel_morph.v;
            for c in rad.iter_mut() {
                *c += (w::rad(outer) - *c) * m;
            }
        }
        let (bg, fg) = if selected {
            (th.primary_container, th.on_primary_container)
        } else {
            (alpha(th.sc_high, if self.st.glass { 215 } else { 255 }), th.on_surface)
        };
        w::panel4(fb, r, rad, bg);
        let val = self.value(id);
        // round tonal icon background, color by row for a bit of rhythm
        let palette = [
            (th.primary_container, th.on_primary_container),
            (th.secondary_container, th.on_secondary_container),
            (th.tertiary_container, th.on_tertiary_container),
        ];
        let (cbg, cfg) = if selected { (th.primary, th.on_primary) } else if main { palette[k % 3] } else { (alpha(th.secondary_container, 200), th.on_secondary_container) };
        let d = if main { 44 } else { 38 };
        let icy = if matches!(val, Val::Slider(..)) { r.y + 30 } else { r.cy() };
        w::icon_circle(fb, r.x + 14 + d / 2, icy, d, icon(id), cbg, cfg);
        let lx = r.x + 28 + d;
        let sub_fg = if selected { alpha(fg, 210) } else { th.on_surface_variant };
        match val {
            Val::Sub(s) => {
                text::draw_base(fb, Face::Title, 17, lx, r.y + 30, label(id), fg, r.w - (lx - r.x) - 40);
                text::draw_base(fb, Face::Body, 14, lx, r.y + 51, &s, sub_fg, r.w - (lx - r.x) - 40);
                text::icon(fb, true, 22, r.x + r.w - 24, r.cy(), ic::CHEVRON_RIGHT, sub_fg);
            }
            Val::Slider(frac, s) => {
                let (_, _, _, cap) = text::metrics(Face::Title, 16);
                text::draw_base(fb, Face::Title, 16, lx, icy + cap / 2, label(id), fg, 300);
                text::draw_right(fb, Face::Label, 15, r.x + r.w - 18, icy + cap / 2, &s, sub_fg);
                let sr = rect(lx - 2, r.y + 50, r.x + r.w - 18 - lx + 2, 24);
                draw_setting_slider(fb, sr, frac, centered(id), selected, &th);
            }
            v => {
                let (_, _, _, cap) = text::metrics(Face::Title, 16);
                text::draw_base(fb, Face::Title, 16, lx, r.cy() + cap / 2, label(id), fg, 330);
                match v {
                    Val::Toggle(on) => w::switch(fb, r.x + r.w - 16, r.cy(), on, &th),
                    Val::Text(s) => w::value(fb, r.x + r.w - 14, r.cy(), &s, if selected { fg } else { th.on_surface_variant }, selected && !info_only(id)),
                    Val::Nav(s) => {
                        text::icon(fb, true, 22, r.x + r.w - 24, r.cy(), ic::CHEVRON_RIGHT, sub_fg);
                        if !s.is_empty() {
                            let s = text::ellipsize(Face::Body, 15, &s, 200);
                            text::draw_right(fb, Face::Body, 15, r.x + r.w - 42, r.cy() + 5, &s, sub_fg);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Glass page: a window of the sharp wallpaper with a live glass pill on it.
    fn draw_glass_preview(&mut self, fb: &mut Surface, r: Rect) {
        let th = self.th.clone();
        let wall = self.wall.clone();
        fb.blit_rr(&wall, r, r.x, r.y, radii(w::rad(28.0)), 255);
        let pill = rect(r.x + 40, r.y + 30, r.w - 80, r.h - 60);
        let moving = self.nav().scroll.active();
        if self.st.glass {
            let src = self.wall_blur.clone();
            let id = self.page_id ^ 0xA11CE;
            self.glass.draw(fb, pill, radii(pill.h as f32 / 2.0), &src, id, th.sc_high, 150, &self.gp, moving);
        } else {
            fb.rrect1(pill, pill.h as f32 / 2.0, th.sc_high);
        }
        text::draw_center(fb, Face::Title, 18, pill, t!("glass.preview"), th.on_surface);
    }
}

fn fmt_speed(v: i32) -> String {
    let x = v as f32 / 100.0;
    if (x - x.round()).abs() < 0.01 {
        format!("{}×", x.round() as i32)
    } else {
        format!("{x}×")
    }
}

/// Settings slider: thick active part, see-through rest, handle bar.
/// `centered`: the active part grows from the middle (−/+ adjustments).
fn draw_setting_slider(fb: &mut Surface, r: Rect, frac: f32, centered: bool, focused: bool, th: &crate::theme::Theme) {
    let frac = frac.clamp(0.0, 1.0);
    let h = 16;
    let tr = rect(r.x, r.cy() - h / 2, r.w, h);
    let hx = r.x + (r.w as f32 * frac) as i32;
    let gap = 6;
    let track = alpha(th.secondary_container, 150);
    let act = if focused { th.on_primary_container } else { th.primary };
    if centered {
        let mid = r.x + r.w / 2;
        fb.rrect(tr, [5.0, 3.0, 3.0, 5.0], track);
        let (a, b) = if hx >= mid { (mid, hx - gap) } else { (hx + gap, mid) };
        if b > a {
            fb.rrect(rect(a, tr.y, b - a, h), radii(3.0), act);
        }
        fb.fill(rect(mid - 1, tr.y - 3, 2, h + 6), alpha(th.on_surface_variant, 160));
    } else {
        let aw = (hx - gap - r.x).max(0);
        if aw > 0 {
            fb.rrect(rect(r.x, tr.y, aw, h), [8.0, 3.0, 3.0, 8.0], act);
        }
        let rx = hx + gap;
        if rx < r.x + r.w {
            fb.rrect(rect(rx, tr.y, r.x + r.w - rx, h), [3.0, 5.0, 5.0, 3.0], track);
        }
        fb.rrect1(rect(r.x + r.w - 8, r.cy() - 2, 4, 4), 2.0, act);
    }
    fb.rrect1(rect(hx - 2, r.cy() - 13, 4, 26), 2.0, act);
}
