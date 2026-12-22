//! Launcher UI. Event driven: when nothing animates the process sleeps in poll()
//! and draws nothing. Frames are only rendered while something moves.
mod dialog;
mod home;
mod keyboard;
mod music;
mod netui;
mod pages;
mod pickers;
mod quick;
mod saver;
mod petui;
mod storeui;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use crate::anim::{self, Anim, EFFECTS, EFFECTS_SLOW, SPATIAL, SPATIAL_FAST};
use crate::assets::Loader;
use crate::display::Display;
use crate::gfx::{alpha, rect, Rect, Surface};
use crate::glass;
use crate::icons as ic;
use crate::input::{Ev, Input, Key};
use crate::installer;
use crate::library::{self, Game};
use crate::text::{self, Face};
use crate::theme::{self, AnimMode, Settings, Theme};
use crate::util::{now_ms, paths, write_str};
use crate::widgets as w;
use crate::{hw, H, W};

pub use dialog::{Act, Dialog};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Main,
    Network,
    Appearance,
    Glass,
    HomeScreen,
    StatusBar,
    Motion,
    Power,
    Games,
    System,
    Music,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    Language,
    Font,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Home,
    Page(Page),
    Wallpapers,
    Colors,
    Choice(Choice),
    Info,
    AddGames,
    Wifi,
    Bluetooth,
    Music,
    MusicList,
    Player,
    Pet,
    Store,
    StoreItem,
}

/// Selection + scroll of one screen on the stack (restored when going back).
#[derive(Clone, Copy)]
pub struct Nav {
    pub sel: usize,
    pub scroll: Anim,
}
impl Nav {
    fn new(sel: usize) -> Nav {
        Nav { sel, scroll: Anim::new(0.0, SPATIAL, 0.3) }
    }
}

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum Overlay {
    None,
    Quick,
    GameMenu,
    Installing,
}

struct InstallJob {
    prog: Arc<Mutex<(String, String, f32)>>,
    handle: Option<std::thread::JoinHandle<installer::Report>>,
    start: u64,
    /// writing the boot logo (true) or putting the old one back (false)
    boot: Option<bool>,
}

pub enum Exit {
    Launch,
    PowerOff,
    Reboot,
}

/// Which blurred backdrop a glass panel refracts.
#[derive(Clone, Copy)]
pub enum Bd {
    Page,
    Home,
    Snap,
}

pub const CPU_OPTS: [(&str, &str); 3] = [("save", "cpu.save"), ("balanced", "cpu.balanced"), ("perf", "cpu.perf")];

pub struct App {
    th: Theme,
    st: Settings,
    gp: glass::Params,
    glass: glass::Cache,
    games: Vec<Game>,
    // backgrounds (all composed once per theme change; frames only copy)
    wall: Rc<Surface>,
    wall_blur: Rc<Surface>,
    wall_home: Rc<Surface>,
    page: Rc<Surface>,
    page_id: u64,
    // home
    sel: usize,
    sel_anim: Anim,
    home_focus: usize, // 0 = icons, 1.. = buttons
    focus_anim: Anim,
    grid_scroll: Anim,
    bg_old: Option<Rc<Surface>>,
    bg: Rc<Surface>,
    bg_blur: Rc<Surface>,
    bg_id: u64,
    bg_fade: Anim,
    bg_key: String,
    bg_due: u64,
    bg_pending: Option<(String, std::path::PathBuf, std::path::PathBuf)>,
    composed: HashMap<String, (Rc<Surface>, Rc<Surface>)>,
    pub assets: Loader,
    /// game icons in another style or shape, made once per size
    pub icon_fx: HashMap<String, Rc<Surface>>,
    pending_n: usize,
    uevent: Option<i32>,
    press: Anim,
    // navigation
    screens: Vec<(Screen, Nav)>,
    overlay: Overlay,
    sheet: Anim,
    snap: Option<Surface>,
    snap_blur: Option<Rc<Surface>>,
    snap_id: u64,
    sheet_img: Option<Rc<Surface>>,
    quick_sel: (usize, usize),
    quick_morph: [Anim; 6],
    gmenu_sel: usize,
    dialog: Option<Dialog>,
    dialog_anim: Anim,
    sel_morph: Anim,
    preview_orig: Option<Settings>,
    toast: Option<(String, u64)>,
    toast_anim: Anim,
    /// the UI coming in (start, back from a game): from black, the content rising a little
    appear: Anim,
    osd: Option<(bool, u64)>,
    battery: (i32, bool),
    bat_t: u64,
    low_warned: bool,
    install: Option<InstallJob>,
    t0: u64,
    exit: Option<Exit>,
    launch: Option<(Anim, Rect, usize)>,
    last_input: u64,
    /// screensaver up since (ms)
    saver: Option<u64>,
    lock: Option<saver::Lock>,
    pet_ui: Option<petui::PetUi>,
    store: Option<storeui::StoreUi>,
    live: Option<crate::livewall::LiveWall>,
    pub net: crate::net::Net,
    kb: Option<keyboard::Keyboard>,
    glass_due: u64,
    taps: (u32, u64),
    no_hints: bool,
    music: Option<Box<music::MusicUi>>,
    /// screen off with music playing (lid closed): nothing is drawn
    pub screen_off: bool,
    lib_tick: u64,
    import_n: usize,
    variant_themes: Vec<Theme>,
    variant_seed: u32,
    pub dirty: bool,
}

fn local_time() -> (i32, i32) {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (tm.tm_hour, tm.tm_min)
    }
}

fn local_date() -> (i32, i32, i32) {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (tm.tm_wday, tm.tm_mday, tm.tm_mon)
    }
}

pub fn clock_str(st: &Settings) -> String {
    let (h, m) = local_time();
    if st.clock24 {
        format!("{h}:{m:02}")
    } else {
        format!("{}:{:02}", if h % 12 == 0 { 12 } else { h % 12 }, m)
    }
}

pub fn date_str() -> String {
    let (wd, d, mo) = local_date();
    let wday = t!(&format!("day.{}", wd.clamp(0, 6)));
    let month = t!(&format!("month.{}", mo.clamp(0, 11)));
    t!("date.fmt", wday, d, month)
}

impl App {
    pub fn new() -> App {
        let st = theme::settings();
        anim::set_mode(st.anim);
        anim::set_speed(st.anim_speed);
        w::set_round(st.corners);
        w::set_swap_ab(st.swap_ab);
        w::set_look(st.corners_btn, st.corners_art, if st.glass { st.g_rim } else { 0 }, st.surf_opacity);
        w::set_logo_flag(&st.pride_logo);
        crate::walls::refresh();
        let th = theme::current(&st);
        let blank = Rc::new(Surface::new(1, 1));
        let mut a = App {
            gp: glass::Params::from(&st),
            glass: glass::Cache::default(),
            th,
            games: Vec::new(),
            wall: blank.clone(),
            wall_blur: blank.clone(),
            wall_home: blank.clone(),
            page: blank.clone(),
            page_id: 1,
            sel: 0,
            sel_anim: Anim::new(0.0, SPATIAL, 0.002),
            home_focus: 0,
            focus_anim: Anim::new(0.0, EFFECTS, 0.01),
            grid_scroll: Anim::new(0.0, SPATIAL, 0.3),
            bg_old: None,
            bg: blank.clone(),
            bg_blur: blank.clone(),
            bg_id: 1,
            bg_fade: Anim::new(1.0, EFFECTS_SLOW, 0.01),
            bg_key: String::new(),
            bg_due: 0,
            bg_pending: None,
            composed: HashMap::new(),
            assets: Loader::new(40),
            icon_fx: HashMap::new(),
            pending_n: installer::pending_count(),
            uevent: hw::uevent_socket(),
            press: Anim::new(0.0, SPATIAL_FAST, 0.01),
            screens: vec![(Screen::Home, Nav::new(0))],
            overlay: Overlay::None,
            sheet: Anim::new(0.0, SPATIAL, 0.003),
            snap: None,
            snap_blur: None,
            snap_id: 1,
            sheet_img: None,
            quick_sel: (0, 0),
            quick_morph: [Anim::new(0.0, SPATIAL_FAST, 0.01); 6],
            gmenu_sel: 0,
            dialog: None,
            dialog_anim: Anim::new(0.0, SPATIAL_FAST, 0.01),
            sel_morph: Anim::new(1.0, SPATIAL_FAST, 0.01),
            preview_orig: None,
            toast: None,
            toast_anim: Anim::new(0.0, SPATIAL_FAST, 0.01),
            appear: { let mut a = Anim::new(0.0, EFFECTS_SLOW, 0.01); a.to(1.0); a },
            osd: None,
            battery: hw::battery(),
            bat_t: now_ms(),
            low_warned: false,
            install: None,
            t0: now_ms(),
            exit: None,
            launch: None,
            last_input: now_ms(),
            saver: None,
            lock: None,
            pet_ui: None,
            store: None,
            live: None,
            net: crate::net::Net::new(),
            kb: None,
            glass_due: 0,
            taps: (0, 0),
            no_hints: false,
            music: None,
            screen_off: false,
            lib_tick: 0,
            import_n: 0,
            variant_themes: Vec::new(),
            variant_seed: 0,
            dirty: true,
            st,
        };
        a.apply_font();
        a.load_wallpaper();
        a.reload_games(None);
        if let Some(id) = crate::util::read_string(&paths().tmp.join("ui_sel")) {
            a.select_by_id(id.trim());
        }
        a.sel_anim.snap(a.sel as f32);
        a.snap_grid();
        a.update_bg(true);
        if paths().tmp.join("sd_ro").exists() {
            a.toast(t!("sd.readonly").to_string());
        }
        for i in 0..6 {
            let on = quick::active(&a, i);
            a.quick_morph[i].snap(if on { 1.0 } else { 0.0 });
        }
        a.warm_visible();
        a.prefetch();
        if a.pending_n > 0 {
            a.start_install();
        }
        a
    }

    // ------------------------------------------------------------------ theme & backgrounds
    fn apply_font(&mut self) {
        let p = crate::fonts::path(&self.st.font);
        text::set_user_font(p.as_deref());
    }

    /// Wallpaper + everything derived from it (blur, grading, scrim, page).
    fn load_wallpaper(&mut self) {
        self.th = theme::current(&self.st);
        self.gp = glass::Params::from(&self.st);
        self.wall = Rc::new(if self.st.saver {
            // battery saver: a flat background, nothing to decode or blur
            let mut s = Surface::new(W, H);
            s.clear(self.th.sc_lowest);
            s
        } else {
            crate::walls::load(&self.st.wallpaper, &self.th)
        });
        self.regrade();
        self.live = crate::livewall::LiveWall::new(&self.st.live_wall, &self.th);
        self.write_splash();
    }

    /// Re-blur/grade only (glass sliders) — the wallpaper stays loaded.
    fn regrade(&mut self) {
        self.gp = glass::Params::from(&self.st);
        let mut blur = crate::walls::blurred(&self.st.wallpaper, &self.wall, self.st.g_blur);
        blur.grade(self.st.g_contrast, self.st.g_saturation, self.st.g_brightness);
        if crate::palettes::get(&self.st.palette).is_some() {
            // a named theme brings its own background: the wallpaper only glows through
            blur.fill(rect(0, 0, W, H), alpha(self.th.surface, if self.th.dark { 165 } else { 175 }));
        }
        self.wall_blur = Rc::new(blur);
        self.bake_backgrounds();
    }

    fn bake_backgrounds(&mut self) {
        let mut home = Surface::new(W, H);
        home.copy_from(&self.wall);
        installer::home_scrim(&mut home, &self.th, &self.st.home_layout, self.st.row_shadow);
        self.wall_home = Rc::new(home);
        let mut page = Surface::new(W, H);
        if self.st.glass {
            page.copy_from(&self.wall_blur);
            page.fill(rect(0, 0, W, H), alpha(self.th.surface, if self.th.dark { 120 } else { 150 }));
        } else {
            page.clear(self.th.surface);
        }
        self.page = Rc::new(page);
        self.page_id += 1;
        self.bg_id += 1;
        self.composed.clear();
        self.glass.clear();
        self.bg_key.clear();
        self.update_bg(true);
        self.dirty = true;
    }

    /// Theme changed (wallpaper/colors/mode): recompute everything visual.
    fn apply_theme(&mut self) {
        self.load_wallpaper();
    }

    /// The boot splash follows the theme: rendered here, shown by `leafyui splash`.
    fn write_splash(&self) {
        if paths().host {
            return;
        }
        let s = render_splash(&self.th);
        let _ = s.save_qoi(&paths().sys.join("data/splash.qoi"));
    }

    fn set_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        let old = self.st.clone();
        theme::update_settings(f);
        self.st = theme::settings();
        self.settings_changed(&old);
    }

    /// React to whatever changed between `old` and the current settings.
    fn settings_changed(&mut self, old: &Settings) {
        let st = self.st.clone();
        anim::set_mode(st.anim);
        anim::set_speed(st.anim_speed);
        let pride_theme = st.pride_logo != old.pride_logo && st.palette == "pride";
        if st.pride_logo != old.pride_logo {
            w::set_logo_flag(&st.pride_logo);
            if !pride_theme {
                self.write_splash();
            }
        }
        w::set_swap_ab(st.swap_ab);
        w::set_look(st.corners_btn, st.corners_art, if st.glass { st.g_rim } else { 0 }, st.surf_opacity);
        if st.corners != old.corners {
            w::set_round(st.corners);
            self.glass.clear();
            self.sheet_img = None;
        }
        self.music_settings(old);
        if st.lang != old.lang {
            crate::i18n::set_lang(&st.lang);
            crate::folders::sync();
            self.pending_n = installer::pending_count();
        }
        if st.font != old.font {
            self.apply_font();
        }
        if pride_theme || st.saver != old.saver || st.wallpaper != old.wallpaper || st.variant != old.variant || st.palette != old.palette || st.mode != old.mode || st.contrast != old.contrast {
            self.apply_theme();
            if pride_theme {
                self.write_splash();
            }
        } else if st.g_blur != old.g_blur || st.g_contrast != old.g_contrast || st.g_saturation != old.g_saturation || st.g_brightness != old.g_brightness {
            // re-blurring takes a moment: debounce while a slider is held
            self.glass_due = now_ms() + 250;
        } else if st.glass != old.glass || st.home_layout != old.home_layout || st.row_shadow != old.row_shadow {
            self.gp = glass::Params::from(&st);
            self.bake_backgrounds();
        } else if self.gp != glass::Params::from(&st) {
            self.gp = glass::Params::from(&st);
            self.glass.clear();
        }
        if st.live_wall != old.live_wall {
            self.live = crate::livewall::LiveWall::new(&st.live_wall, &self.th);
        }
        if st.sort != old.sort || st.fav_first != old.fav_first {
            self.reload_games(None);
        }
        if st.home_layout != old.home_layout {
            self.snap_grid();
        }
        if st.home_bg_art != old.home_bg_art {
            self.bg_key.clear();
            self.update_bg(true);
        }
        self.dirty = true;
    }

    // ------------------------------------------------------------------ data
    fn reload_games(&mut self, keep: Option<String>) {
        let keep = keep.or_else(|| self.games.get(self.sel).map(|g| g.id.clone()));
        self.games = library::load();
        library::sort(&mut self.games, &self.st.sort, self.st.fav_first);
        self.sel = 0;
        if let Some(k) = keep {
            self.select_by_id(&k);
        }
        self.sel = self.sel.min(self.games.len().saturating_sub(1));
        self.dirty = true;
    }

    fn select_by_id(&mut self, id: &str) {
        if let Some(i) = self.games.iter().position(|g| g.id == id) {
            self.sel = i;
        }
    }

    fn cur_game(&self) -> Option<usize> {
        (self.sel < self.games.len()).then_some(self.sel)
    }

    fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), now_ms() + 3500));
        self.toast_anim.snap(0.0);
        self.toast_anim.to(1.0);
        self.dirty = true;
    }

    fn start_install(&mut self) {
        let prog = Arc::new(Mutex::new((t!("install.preparing").to_string(), String::new(), 0.0f32)));
        let p2 = prog.clone();
        let handle = std::thread::spawn(move || {
            installer::install_all(&mut |stage, name, f| {
                *p2.lock().unwrap() = (stage.to_string(), name.to_string(), f);
            })
        });
        self.install = Some(InstallJob { prog, handle: Some(handle), start: now_ms(), boot: None });
        write_str(&paths().tmp.join("busy"), "install");
        self.overlay = Overlay::Installing;
        hw::cpu_profile("balanced");
        self.dirty = true;
    }

    /// Old games from .backup: copied into the games folder, then installed.
    pub(super) fn start_import(&mut self) {
        let prog = Arc::new(Mutex::new((t!("import.copying").to_string(), String::new(), 0.0f32)));
        let p2 = prog.clone();
        let handle = std::thread::spawn(move || {
            let mut cb = |stage: &str, name: &str, f: f32| *p2.lock().unwrap() = (stage.to_string(), name.to_string(), f);
            let out = crate::importer::copy_all(&mut cb);
            let mut rep = installer::install_all(&mut cb);
            rep.imported = out.copied;
            rep.import_full = out.no_space;
            rep.errors.extend(out.errors);
            rep
        });
        self.install = Some(InstallJob { prog, handle: Some(handle), start: now_ms(), boot: None });
        write_str(&paths().tmp.join("busy"), "import");
        self.overlay = Overlay::Installing;
        hw::cpu_profile("balanced");
        self.dirty = true;
    }

    /// Boot logo and charging pictures into the boot partition (bootlogo.sh).
    pub(super) fn start_bootlogo(&mut self, apply: bool) {
        let prog = Arc::new(Mutex::new((t!("bootlogo.step.read").to_string(), String::new(), 0.05f32)));
        let p2 = prog.clone();
        let handle = std::thread::spawn(move || {
            let mut rep = installer::Report::default();
            let script = paths().sys.join("bin/bootlogo.sh");
            let log = std::fs::File::create(paths().logs.join("bootlogo.log")).ok();
            let mut cmd = std::process::Command::new("sh");
            cmd.arg(&script).arg(if apply { "apply" } else { "restore" }).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped());
            if let Some(f) = log.as_ref().and_then(|f| f.try_clone().ok()) {
                cmd.stderr(f);
            }
            let Ok(mut child) = cmd.spawn() else {
                rep.errors.push("bootlogo.sh".into());
                return rep;
            };
            // the script's STEP lines move the progress; everything goes to the log too
            if let Some(out) = child.stdout.take() {
                use std::io::{BufRead, Write};
                let mut log = log;
                for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                    if let Some(l) = log.as_mut() {
                        let _ = writeln!(l, "{line}");
                    }
                    if let Some(step) = line.strip_prefix("STEP ") {
                        let (key, f) = match step {
                            "read" => ("bootlogo.step.read", 0.1),
                            "build" => ("bootlogo.step.build", 0.3),
                            "write" => ("bootlogo.step.write", 0.6),
                            _ => ("bootlogo.step.verify", 0.9),
                        };
                        *p2.lock().unwrap() = (t!(key).to_string(), String::new(), f);
                    }
                }
            }
            let _ = child.wait();
            let res = std::fs::read_to_string(paths().tmp.join("bootlogo.result")).unwrap_or_default();
            if res.trim() != "OK" {
                rep.errors.push(res.trim().trim_start_matches("FAIL ").to_string());
            }
            rep
        });
        self.install = Some(InstallJob { prog, handle: Some(handle), start: now_ms(), boot: Some(apply) });
        write_str(&paths().tmp.join("busy"), "bootlogo");
        self.overlay = Overlay::Installing;
        self.dirty = true;
    }

    fn poll_install(&mut self) {
        let done = self.install.as_ref().is_some_and(|j| j.handle.as_ref().is_some_and(|h| h.is_finished()));
        if !done {
            return;
        }
        let mut job = self.install.take().unwrap();
        let rep = job.handle.take().unwrap().join().unwrap_or_default();
        if let Some(apply) = job.boot {
            let _ = std::fs::remove_file(paths().tmp.join("busy"));
            self.overlay = Overlay::None;
            let (title, body, buttons) = if rep.errors.is_empty() {
                hw::play("confirm");
                (
                    t!("bootlogo.done"),
                    if apply { t!("bootlogo.done_body") } else { t!("bootlogo.restored_body") }.to_string(),
                    vec![(t!("common.ok").to_string(), dialog::Act::Close), (t!("power.restart").to_string(), dialog::Act::Reboot)],
                )
            } else {
                hw::play("error");
                (t!("bootlogo.failed"), t!("bootlogo.failed_body", rep.errors.join(", ")), vec![(t!("common.ok").to_string(), dialog::Act::Close)])
            };
            self.dialog = Some(dialog::Dialog::new(title, &body, buttons));
            self.open_dialog();
            self.dirty = true;
            return;
        }
        self.pending_n = installer::pending_count();
        self.import_n = crate::importer::find().len();
        let meta = paths().meta.to_string_lossy().to_string();
        self.assets.invalidate_prefix(&meta);
        self.assets.invalidate_prefix(&paths().sys.join("data/walls").to_string_lossy());
        let _ = std::fs::remove_file(paths().tmp.join("busy"));
        self.overlay = Overlay::None;
        hw::cpu_profile("ui");
        crate::walls::refresh();
        if !rep.walls.is_empty() || crate::walls::seed(&self.st.wallpaper).is_some() != (self.th.seed != theme::DEFAULT_SEED) {
            self.apply_theme();
        }
        let first = rep.installed.first().cloned();
        self.reload_games(None);
        if let Some(t) = first {
            if let Some(i) = self.games.iter().position(|g| g.title == t) {
                self.sel = i;
                self.sel_anim.snap(i as f32);
                self.snap_grid();
            }
        }
        self.update_bg(true);
        hw::play(if rep.errors.is_empty() { "confirm" } else { "error" });
        let s = rep.summary();
        if !s.is_empty() {
            self.toast(s);
        }
    }

    fn sleep_now(&mut self) {
        self.overlay = Overlay::None;
        self.snap = None;
        crate::daemon::request(libc::SIGUSR1);
        self.bat_t = 0;
        self.dirty = true;
    }

    /// Freeze what's behind a sheet: dimmed copy + blurred, tinted copy for glass.
    /// Freeze what's behind a sheet: the current screen redrawn without its
    /// hint bar (the sheet brings its own, and a wider one would peek out).
    fn open_snapshot(&mut self, _fb: &Surface) {
        let mut dim = Surface::new(W, H);
        self.no_hints = true;
        self.draw(&mut dim);
        self.no_hints = false;
        let mut g = dim.blur(self.st.g_blur.max(30));
        g.grade(self.st.g_contrast, self.st.g_saturation, self.st.g_brightness);
        dim.fill(rect(0, 0, W, H), if self.th.dark { 0x6E000000 } else { 0x50000000 });
        self.snap_blur = Some(Rc::new(g));
        self.snap = Some(dim);
        self.snap_id += 1;
        self.sheet_img = None;
    }

    fn close_sheet(&mut self) {
        self.sheet.to(0.0);
        if anim::mode() == AnimMode::Off {
            self.overlay = Overlay::None;
        }
        hw::play("back");
        self.dirty = true;
    }

    fn screen(&self) -> Screen {
        self.screens.last().unwrap().0
    }
    fn nav(&mut self) -> &mut Nav {
        &mut self.screens.last_mut().unwrap().1
    }

    fn push(&mut self, s: Screen) {
        let sel = match s {
            Screen::Wallpapers => {
                let ws = crate::walls::list();
                let thumbs: Vec<_> = ws.iter().map(|w| crate::walls::thumb_path(&w.id)).collect();
                self.assets.want(&thumbs);
                self.preview_orig = Some(self.st.clone());
                ws.iter().position(|w| w.id == self.st.wallpaper).unwrap_or(0)
            }
            Screen::Colors => {
                crate::palettes::load_user();
                self.preview_orig = Some(self.st.clone());
                pickers::color_current(&self.st)
            }
            Screen::Choice(c) => {
                if c == Choice::Font {
                    crate::fonts::refresh();
                }
                pickers::choice_current(self, c)
            }
            Screen::Page(p) => {
                if p == Page::Games {
                    self.import_n = crate::importer::find().len();
                }
                pages::first_item(self, p)
            }
            Screen::Wifi => {
                self.net.wifi_scan();
                0
            }
            Screen::Bluetooth => {
                self.net.bt_refresh();
                0
            }
            _ => 0,
        };
        let mut nav = Nav::new(sel);
        nav.scroll.snap(0.0);
        self.screens.push((s, nav));
        self.sel_morph.snap(0.0);
        self.sel_morph.to(1.0);
        hw::play("select");
        self.dirty = true;
    }

    fn pop(&mut self) {
        if self.screens.len() > 1 {
            self.screens.pop();
            hw::play("back");
        }
        self.dirty = true;
    }

    /// Open settings from anywhere (quick panel, Start).
    fn open_settings(&mut self) {
        self.screens.truncate(1);
        self.push(Screen::Page(Page::Main));
    }

    // ------------------------------------------------------------------ input
    pub fn handle(&mut self, mut ev: Ev, input: &Input, fb: &Surface) {
        // A and B swapped (Settings > System): only in the launcher, games keep theirs
        if self.st.swap_ab {
            ev.key = match ev.key {
                Key::A => Key::B,
                Key::B => Key::A,
                k => k,
            };
        }
        if self.screen_off {
            // lid closed, music on: the shoulder buttons still reach the player
            if ev.pressed && !ev.repeat {
                self.music_remote(ev.key);
            }
            return;
        }
        self.dirty = true;
        self.last_input = now_ms();
        if self.saver_key(&ev) {
            return;
        }
        if let Some(l) = self.live.as_mut() {
            l.wake();
        }
        if self.launch.is_some() || self.exit.is_some() {
            return;
        }
        if !ev.pressed {
            if ev.key == Key::A {
                self.press.to(0.0);
            }
            return;
        }
        match ev.key {
            Key::VolUp | Key::VolDown => {
                let d = if ev.key == Key::VolUp { 1 } else { -1 };
                let bri = input.held(Key::Menu);
                if bri {
                    hw::brightness_set(hw::brightness_level() + d);
                } else {
                    hw::volume_set(hw::volume_level() + d);
                    hw::play("nav");
                }
                self.osd = Some((bri, now_ms() + 1400));
                return;
            }
            Key::Power => return,
            _ => {}
        }
        if self.overlay == Overlay::Installing {
            return;
        }
        if self.kb.is_some() {
            return self.key_keyboard(ev.key);
        }
        if self.dialog.is_some() {
            return self.key_dialog(ev.key);
        }
        match self.overlay {
            Overlay::Quick => return self.key_quick(ev.key),
            Overlay::GameMenu => return self.key_gmenu(ev.key),
            _ => {}
        }
        if matches!(ev.key, Key::Menu | Key::Select) {
            return self.open_quick(fb);
        }
        match self.screen() {
            Screen::Home => self.key_home(ev.key, fb),
            Screen::Page(p) => self.key_page(p, ev.key),
            Screen::Wallpapers => self.key_walls(ev.key),
            Screen::Colors => self.key_colors(ev.key),
            Screen::Choice(c) => self.key_choice(c, ev.key),
            Screen::Info if ev.key == Key::A => self.info_tap(),
            Screen::Info => {
                if matches!(ev.key, Key::B | Key::A) {
                    self.pop()
                } else if matches!(ev.key, Key::Up | Key::Down) {
                    let d = if ev.key == Key::Down { 60.0 } else { -60.0 };
                    let n = self.nav();
                    let t = (n.scroll.target() + d).max(0.0);
                    n.scroll.to(t);
                }
            }
            Screen::AddGames => self.key_add(ev.key),
            Screen::Pet => self.key_pet(ev.key),
            Screen::Store => self.key_store(ev.key),
            Screen::StoreItem => self.key_store_item(ev.key),
            Screen::Wifi => self.key_wifi(ev.key),
            Screen::Bluetooth => self.key_bt(ev.key),
            Screen::Music => self.key_music(ev.key),
            Screen::MusicList => self.key_mlist(ev.key),
            Screen::Player => self.key_player(ev.key),
        }
    }

    // ------------------------------------------------------------------ time
    /// Advance animations. Returns true if another frame is needed.
    pub fn step(&mut self, dt: f32) -> bool {
        let now = now_ms();
        let mut active = false;
        self.saver_check();
        active |= self.store_step(dt);
        if self.saver_animating() || self.pet_animating() || self.store_animating() {
            active = true;
        }
        if self.bg_due != 0 && now >= self.bg_due {
            self.update_bg(true);
        }
        if self.glass_due != 0 && now >= self.glass_due {
            self.glass_due = 0;
            self.regrade();
        }
        if self.assets.poll() {
            self.dirty = true;
        }
        if self.bg_pending.is_some() {
            self.poll_bg();
        }
        if let Some(fd) = self.uevent {
            if hw::uevent_power(fd) {
                self.bat_t = 0;
            }
        }
        if self.net.poll() {
            self.dirty = true;
            if !matches!(self.screen(), Screen::Wifi | Screen::Bluetooth) {
                if let Some(m) = self.net.take_msg() {
                    self.toast(m);
                }
            }
        }
        active |= self.sel_anim.step(dt);
        active |= self.focus_anim.step(dt);
        active |= self.grid_scroll.step(dt);
        active |= self.bg_fade.step(dt);
        if !self.bg_fade.active() && self.bg_old.is_some() {
            self.bg_old = None;
        }
        active |= self.press.step(dt);
        active |= self.sheet.step(dt);
        if self.sheet.v <= 0.001 && self.sheet.target() == 0.0 && matches!(self.overlay, Overlay::Quick | Overlay::GameMenu) {
            self.overlay = Overlay::None;
            self.snap = None;
            self.snap_blur = None;
            self.sheet_img = None;
            active = true;
        }
        for m in self.quick_morph.iter_mut() {
            active |= m.step(dt);
        }
        active |= self.dialog_anim.step(dt);
        for (_, n) in self.screens.iter_mut() {
            active |= n.scroll.step(dt);
        }
        active |= self.sel_morph.step(dt);
        active |= self.toast_anim.step(dt);
        active |= self.appear.step(dt);
        if let Some(k) = self.kb.as_mut() {
            active |= k.step(dt);
        }
        if let Some((a, _, _)) = self.launch.as_mut() {
            active |= a.step(dt);
            if !a.active() {
                self.exit = Some(Exit::Launch);
            }
        }
        if let Some((_, until)) = &self.toast {
            if now > *until {
                self.toast = None;
                self.dirty = true;
            }
        }
        if let Some((_, until)) = self.osd {
            if now > until {
                self.osd = None;
                self.dirty = true;
            }
        }
        if self.bat_t == 0 || now - self.bat_t > 55_000 {
            let b = hw::battery();
            if b.1 && !self.battery.1 {
                hw::play("charge");
            }
            if b != self.battery {
                self.dirty = true;
            }
            self.battery = b;
            self.bat_t = now;
            if !b.1 && b.0 <= self.st.low_battery {
                if !self.low_warned {
                    self.low_warned = true;
                    hw::play("lowbat");
                    self.toast(t!("battery.low", b.0));
                }
            } else if b.0 > self.st.low_battery + 2 || b.1 {
                self.low_warned = false;
            }
        }
        if self.install.is_some() {
            self.poll_install();
            active |= anim::mode() != AnimMode::Off;
            self.dirty = true;
        }
        if self.live_active() {
            let l = self.live.as_mut().unwrap();
            if l.step(dt) {
                self.dirty = true;
            }
            active = true;
        }
        active |= self.music_step(dt);
        // library and mini player: time moves once a second while playing
        if self.music_playing() && matches!(self.screen(), Screen::Music | Screen::MusicList) && self.overlay == Overlay::None && now - self.lib_tick >= 1000 {
            self.lib_tick = now;
            self.dirty = true;
        }
        active
    }

    /// The animated wallpaper runs only on the home screen, for a while after input.
    fn live_active(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.awake())
            && self.screen() == Screen::Home
            && self.overlay == Overlay::None
            && self.dialog.is_none()
            && self.launch.is_none()
    }

    /// Frame interval: the live wallpaper runs at 20 fps, UI motion at 60.
    pub fn frame_ms(&self) -> u64 {
        let ui_moving = self.appear.active() || self.sel_anim.active() || self.sheet.active() || self.bg_fade.active() || self.dialog_anim.active() || self.sel_morph.active() || self.press.active() || self.focus_anim.active() || self.grid_scroll.active() || self.launch.is_some() || self.screens.iter().any(|(_, n)| n.scroll.active()) || self.toast_anim.active() || self.quick_morph.iter().any(|m| m.active());
        if !ui_moving && self.screen() == Screen::Pet {
            33
        } else if !ui_moving && self.live_active() {
            50
        } else if let (false, Some(ms)) = (ui_moving, self.music_frame_ms()) {
            ms
        } else {
            16
        }
    }

    /// Time until something changes on its own (clock, toast, OSD, debounce).
    pub fn idle_timeout(&self) -> i32 {
        let now = now_ms();
        let mut t: u64 = 60_000 - (crate::util::now_epoch() as u64 % 60) * 1000 + 50;
        if self.install.is_some() {
            t = t.min(250);
        }
        if let Some(w) = self.saver_wait() {
            t = t.min(w.max(0) as u64 + 5);
        }
        if let Some((_, u)) = &self.toast {
            t = t.min(u.saturating_sub(now) + 5);
        }
        if let Some((_, u)) = self.osd {
            t = t.min(u.saturating_sub(now) + 5);
        }
        if self.bg_due != 0 {
            t = t.min(self.bg_due.saturating_sub(now) + 1);
        }
        if self.glass_due != 0 {
            t = t.min(self.glass_due.saturating_sub(now) + 1);
        }
        if self.net.busy() {
            t = t.min(200);
        }
        if self.music.is_some() {
            // track changes, state saving; each second on the library while playing
            let lib = self.music_playing() && matches!(self.screen(), Screen::Music | Screen::MusicList);
            t = t.min(if lib { (self.lib_tick + 1000).saturating_sub(now) + 1 } else { 2000 });
        }
        t.min(60_000) as i32
    }

    /// Extra file descriptors the main loop sleeps on (image loader, kernel uevents).
    pub fn fds(&self) -> Vec<libc::pollfd> {
        let mut v = vec![libc::pollfd { fd: self.assets.fd(), events: libc::POLLIN, revents: 0 }];
        if let Some(u) = self.uevent {
            v.push(libc::pollfd { fd: u, events: libc::POLLIN, revents: 0 });
        }
        v
    }

    pub fn exit(&mut self) -> Option<Exit> {
        self.exit.take()
    }

    // ------------------------------------------------------------------ drawing
    pub fn draw(&mut self, fb: &mut Surface) {
        self.assets.begin_frame();
        fb.reset_clip();
        if matches!(self.overlay, Overlay::Quick | Overlay::GameMenu) && self.snap.is_some() {
            fb.copy_from(self.snap.as_ref().unwrap());
            if self.overlay == Overlay::Quick {
                self.draw_quick(fb);
            } else {
                self.draw_gmenu(fb);
            }
        } else {
            match self.screen() {
                Screen::Home => self.draw_home(fb),
                Screen::Page(p) => self.draw_page(fb, p),
                Screen::Wallpapers => self.draw_walls(fb),
                Screen::Colors => self.draw_colors(fb),
                Screen::Choice(c) => self.draw_choice(fb, c),
                Screen::Info => self.draw_info(fb),
                Screen::AddGames => self.draw_add(fb),
                Screen::Pet => self.draw_pet(fb),
                Screen::Store => self.draw_store(fb),
                Screen::StoreItem => self.draw_store_item(fb),
                Screen::Wifi => self.draw_wifi(fb),
                Screen::Bluetooth => self.draw_bt(fb),
                Screen::Music => self.draw_music(fb),
                Screen::MusicList => self.draw_mlist(fb),
                Screen::Player => self.draw_player(fb),
            }
        }
        if self.overlay == Overlay::Installing {
            self.draw_installing(fb);
        }
        if self.kb.is_some() {
            self.draw_keyboard(fb);
        }
        if self.dialog.is_some() {
            self.draw_dialog(fb);
        }
        self.draw_osd(fb);
        self.draw_toast(fb);
        self.draw_lock(fb);
        self.draw_saver(fb);
        self.draw_launch(fb);
        let ap = self.appear.v;
        if ap < 0.999 && self.launch.is_none() {
            // rise: shift the frame up from a few px lower, and fade in from black
            let off = ((1.0 - ap) * 14.0) as i32;
            if off > 0 {
                let w = W as usize;
                fb.px.copy_within(0..w * (H - off) as usize, w * off as usize);
                fb.fill(rect(0, 0, W, off), 0xFF000000);
            }
            fb.fill(rect(0, 0, W, H), alpha(0xFF000000, ((1.0 - ap) * 255.0) as i32));
        }
    }

    /// Clock, battery, radios. Each can sit left, center or right.
    fn draw_status(&self, fb: &mut Surface) {
        let th = &self.th;
        let st = &self.st;
        let clock = clock_str(st);
        let (_, _, _, cap) = text::metrics(Face::Title, 18);
        let cy = 25;
        let clock_w = text::measure(Face::Title, 18, &clock);
        let (pct, chg) = self.battery;
        let bat_w = w::battery_width(st.battery_style, pct, chg);
        let mut music: Vec<char> = Vec::new();
        if self.music_playing() && self.screen() != Screen::Player {
            music.push(ic::MUSIC_NOTE);
        }
        let mut net: Vec<char> = Vec::new();
        if self.net.wifi_on() {
            net.push(self.net.wifi_icon());
        }
        if self.net.bt_on() {
            net.push(if self.net.bt_connected() { ic::BLUETOOTH_CONNECTED } else { ic::BLUETOOTH });
        }
        let icons_w = |v: &Vec<char>| v.len() as i32 * 22 - 4;
        let margin = 26;
        // each item sits where the user put it; items in one place go side by side
        // (clock, music, radios, battery), the battery outermost on the right
        enum It<'a> {
            Clock,
            Icons(&'a Vec<char>),
            Battery,
        }
        let mut slots: [Vec<(i32, It)>; 3] = Default::default();
        slots[st.clock_pos.clamp(0, 2) as usize].push((clock_w, It::Clock));
        if !music.is_empty() {
            slots[st.music_pos.clamp(0, 2) as usize].push((icons_w(&music), It::Icons(&music)));
        }
        if !net.is_empty() {
            slots[st.net_pos.clamp(0, 2) as usize].push((icons_w(&net), It::Icons(&net)));
        }
        let bp = st.battery_pos.clamp(0, 2) as usize;
        if bp == 0 {
            slots[0].insert(0, (bat_w, It::Battery));
        } else {
            slots[bp].push((bat_w, It::Battery));
        }
        for (pos, items) in slots.iter().enumerate() {
            if items.is_empty() {
                continue;
            }
            let total: i32 = items.iter().map(|i| i.0).sum::<i32>() + (items.len() as i32 - 1) * 12;
            let mut x = match pos {
                0 => margin,
                1 => (W - total) / 2,
                _ => W - margin - total,
            };
            for (wd, it) in items {
                match it {
                    It::Clock => {
                        text::draw_base(fb, Face::Title, 18, x, cy + cap / 2, &clock, th.on_surface, 0);
                    }
                    It::Icons(v) => {
                        for (k, r) in v.iter().enumerate() {
                            text::icon(fb, true, 18, x + 9 + k as i32 * 22, cy, *r, th.on_surface);
                        }
                    }
                    It::Battery => w::battery(fb, x, cy, pct, chg, st.battery_style, st.low_battery, th),
                }
                x += wd + 12;
            }
        }
    }

    /// Glass panel over one of the backdrops; static panels are cached.
    #[allow(clippy::too_many_arguments)]
    fn glass_panel(&mut self, fb: &mut Surface, r: Rect, rad: [f32; 4], tint: u32, base_alpha: i32, bd: Bd, moving: bool) {
        let (src, id) = match bd {
            Bd::Page => (self.page.clone(), self.page_id),
            Bd::Home => (self.bg_blur.clone(), self.bg_id ^ hash_str(&self.bg_key)),
            Bd::Snap => match &self.snap_blur {
                Some(s) => (s.clone(), self.snap_id << 32),
                None => (self.wall_blur.clone(), self.page_id),
            },
        };
        self.glass.draw(fb, r, rad, &src, id, tint, base_alpha, &self.gp, moving);
    }

    /// Floating hint toolbar (glass) at the bottom center.
    fn draw_hints(&mut self, fb: &mut Surface, hints: &[(&str, &str)], bd: Bd) {
        if !self.st.show_hints || hints.is_empty() || self.no_hints {
            return;
        }
        let th = self.th.clone();
        let hw_ = w::hints_bar_width(hints);
        let r = hint_rect(hw_);
        self.glass_panel(fb, r, crate::gfx::radii(w::rad(w::HINT_RADIUS)), th.sc_high, 160, bd, false);
        w::hints_content(fb, r, hints, &th);
    }

    fn page_bg(&self, fb: &mut Surface) {
        fb.copy_from(&self.page);
    }

    /// Large title that scrolls with the content (`scroll` px), status bar on top.
    fn page_header(&self, fb: &mut Surface, title: &str, scroll: i32) {
        let y = 92 - scroll;
        if y > 30 {
            fb.set_clip(rect(0, 48, W, H - 48));
            text::draw_base(fb, Face::Display, 34, 30, y, title, self.th.on_surface, W - 60);
            fb.reset_clip();
        }
        // content slides under the status bar: fade it out there
        if scroll > 0 {
            fb.copy_region(&self.page, rect(0, 0, W, 44));
            let top = alpha(self.th.surface, 0);
            let _ = top;
        }
        self.draw_status(fb);
    }

    /// Android 17 style app launch: the icon's container grows into the screen
    /// (corners easing out), filled with a splash in the game's own color with
    /// its icon in the middle; home dims behind it; it ends in black, where the
    /// game starts.
    fn draw_launch(&mut self, fb: &mut Surface) {
        let Some((a, from, gi)) = &self.launch else { return };
        let (v, from, gi) = (a.v, *from, *gi);
        let t = v.clamp(0.0, 1.0);
        // the container: position springs (v may overshoot a little), size eases
        let to = rect(0, 0, W, H);
        let lr = |a: i32, b: i32, k: f32| a + ((b - a) as f32 * k).round() as i32;
        let k = v.clamp(0.0, 1.04);
        let r = rect(lr(from.x, to.x, k), lr(from.y, to.y, k), lr(from.w, to.w, k), lr(from.h, to.h, k));
        let r = r.intersect(to);
        let rad0 = w::icon_radius(from.w);
        let rad = rad0 + (0.0 - rad0) * (t * t);
        fb.fill(to, alpha(0xFF000000, (t * 150.0) as i32));
        let icon = self.icon_for(gi, crate::library::ICON_BIG).and_then(|p| self.assets.get(&p));
        // the splash color: the icon's average, made calm on the theme's surface
        let splash = match &icon {
            Some(img) => {
                let (mut rs, mut gs, mut bs, mut n) = (0u64, 0u64, 0u64, 0u64);
                for p in img.px.iter().step_by(37) {
                    if p >> 24 > 200 {
                        rs += ((p >> 16) & 255) as u64;
                        gs += ((p >> 8) & 255) as u64;
                        bs += (p & 255) as u64;
                        n += 1;
                    }
                }
                let n = n.max(1);
                let avg = 0xFF000000 | ((rs / n) as u32) << 16 | ((gs / n) as u32) << 8 | (bs / n) as u32;
                crate::gfx::mix(self.th.sc | 0xFF000000, avg, 0.45)
            }
            None => self.th.primary_container | 0xFF000000,
        };
        let cf = (t * 2.5).min(1.0);
        fb.rrect1(r, rad, crate::gfx::mix(self.th.sc_highest | 0xFF000000, splash, cf));
        // the icon stays in the middle of the container, growing a bit
        let s = (from.w as f32 + (144.0 - from.w as f32) * t).round() as i32;
        let ir = rect(r.cx() - s / 2, r.cy() - s / 2, s, s);
        match (&icon, self.st.icon_style.as_str()) {
            (Some(img), "art") => fb.blit_scaled_rr(img, ir, crate::gfx::radii(w::icon_radius(s)), 255),
            _ => w::themed_icon(fb, ir, &self.games[gi].title, &self.th),
        }
        // the last part goes to black, where the game's first frame appears
        let out = ((v - 0.72) / 0.28).clamp(0.0, 1.0);
        if out > 0.0 {
            fb.fill(to, alpha(0xFF000000, (out * out * 255.0) as i32));
        }
    }
}

pub fn hint_rect(width: i32) -> Rect {
    rect((W - width) / 2, H - 12 - w::HINT_H, width, w::HINT_H)
}

fn hash_str(s: &str) -> u64 {
    s.bytes().fold(1469598103934665603u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211))
}

/// Boot splash in the current theme: the leaf, the name, nothing else.
pub fn render_splash(th: &Theme) -> Surface {
    let mut s = Surface::new(W, H);
    s.clear(th.sc_lowest);
    w::logo(&mut s, W as f32 / 2.0, 196.0, 132.0, th);
    text::draw_center(&mut s, Face::Display, 40, rect(0, 300, W, 50), "LeafyUI", th.on_surface);
    text::draw_center(&mut s, Face::Body, 15, rect(0, 344, W, 24), "for Miyoo Flip", th.on_surface_variant);
    s
}

// ------------------------------------------------------------------ main loop
static WAKE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn on_usr1(_: libc::c_int) {
    WAKE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The daemon turned the screen off or on (lid with music playing).
fn screen_is_off() -> bool {
    paths().tmp.join("screen_off").exists()
}

pub fn run(sim: Option<String>) -> i32 {
    let host = paths().host;
    // the daemon signals screen off/on; without a handler SIGUSR1 would end us
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_usr1 as extern "C" fn(libc::c_int) as usize;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(libc::SIGUSR1, &sa, std::ptr::null_mut());
    }
    // a leftover from a crash would keep the console from sleeping
    let _ = std::fs::remove_file(paths().tmp.join("music"));
    let _ = std::fs::remove_file(paths().tmp.join("screen_off"));
    crate::util::write_str(&paths().tmp.join("ui.pid"), &std::process::id().to_string());
    hw::cpu_profile("ui");
    let mut disp = Display::open(host);
    let mut input = Input::new(host);
    let mut fb = Surface::new(W, H);
    let mut app = App::new();
    app.lock_now();

    if let Some(script) = sim {
        let code = crate::sim::run(&mut app, &mut fb, &mut disp, &mut input, &script);
        let _ = std::fs::remove_file(paths().tmp.join("ui.pid"));
        return code;
    }

    let mut last = now_ms();
    let mut frame_due = 0u64;
    loop {
        if WAKE.swap(false, std::sync::atomic::Ordering::Relaxed) {
            let off = screen_is_off();
            if std::fs::remove_file(paths().tmp.join("woke")).is_ok() {
                app.lock_now();
                app.dirty = true;
            }
            if off && !app.screen_off {
                app.lock_now();
            }
            if off != app.screen_off {
                app.screen_off = off;
                app.dirty = !off;
                last = now_ms();
            }
        }
        if app.screen_off {
            // music only: no frames, no animation, a slow look at the player
            app.music_idle();
            let mut fds = input.fds();
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 5000) };
            for ev in input.read() {
                app.handle(ev, &input, &fb);
            }
            continue;
        }
        let mut fds = input.fds();
        fds.extend(app.fds());
        let animating = app.step(((now_ms() - last) as f32 / 1000.0).min(0.1));
        last = now_ms();
        if app.dirty || animating {
            app.draw(&mut fb);
            disp.present(&fb);
            app.dirty = false;
            frame_due = now_ms() + app.frame_ms();
        }
        if let Some(ex) = app.exit() {
            let _ = std::fs::remove_file(paths().tmp.join("ui.pid"));
            app.stop_music();
            app.net.shutdown();
            match ex {
                Exit::Launch => {
                    disp.clear_hw();
                    return 0;
                }
                Exit::PowerOff => {
                    write_str(&paths().tmp.join("poweroff"), "1");
                    shutdown_screen(&mut fb, &mut disp, &app.th);
                    return 0;
                }
                Exit::Reboot => {
                    write_str(&paths().tmp.join("reboot"), "1");
                    shutdown_screen(&mut fb, &mut disp, &app.th);
                    return 0;
                }
            }
        }
        let mut timeout = if animating { frame_due.saturating_sub(now_ms()) as i32 } else { app.idle_timeout() };
        if let Some(r) = input.repeat_timeout() {
            timeout = timeout.min(r as i32);
        }
        if !input.has_pad() {
            timeout = timeout.min(1000);
        }
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout.max(0)) };
        for ev in input.read() {
            app.handle(ev, &input, &fb);
        }
    }
}

fn shutdown_screen(fb: &mut Surface, disp: &mut Display, th: &Theme) {
    let mut s = render_splash(th);
    text::draw_center(&mut s, Face::Body, 15, rect(0, 420, W, 24), t!("power.goodbye"), th.on_surface_variant);
    fb.copy_from(&s);
    disp.present(fb);
}
