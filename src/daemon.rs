//! Background daemon (always running): power button, lid, volume/brightness keys
//! during games, idle dim/sleep, critical battery, headphone jack.
//! It sleeps in poll() and only wakes on input, signals or its own deadlines.
use std::fs;
use std::io::{Read, Seek};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::gamemenu::{self, GameMenu};
use crate::hw;
use crate::input::{Input, Key};
use crate::theme;
use crate::util::{now_epoch, now_ms, paths, read_int, read_string, write_str, Kv};

const POWER_HOLD_MS: u64 = 2500;
const MENU_HOLD_MS: u64 = 1500;

fn pid_alive(name: &str) -> Option<i32> {
    let pid = read_int(&paths().tmp.join(name), 0) as i32;
    (pid > 1 && unsafe { libc::kill(pid, 0) } == 0).then_some(pid)
}

/// Tell the launcher the screen went off or on (it stops drawing while off).
fn notify_ui() {
    if let Some(pid) = pid_alive("ui.pid") {
        unsafe { libc::kill(pid, libc::SIGUSR1) };
    }
}

pub fn ui_running() -> bool {
    pid_alive("ui.pid").is_some()
}
pub fn game_pid() -> Option<i32> {
    pid_alive("game.pid")
}

/// Ask the daemon for something: SIGUSR1 = suspend now, SIGUSR2 = settings changed.
pub fn request(sig: i32) {
    if let Some(pid) = pid_alive("daemon.pid") {
        unsafe { libc::kill(pid, sig) };
    }
}

pub fn persist_levels() {
    let mut kv = Kv::default();
    for o in hw::OUTPUTS {
        kv.set(&format!("volume_{o}"), hw::volume_of(o));
    }
    kv.set("brightness", hw::brightness_level());
    let p = paths().cfg.join("levels.txt");
    if Kv::load(&p).0 != kv.0 {
        let _ = kv.save(&p);
    }
}

/// Restore volume/brightness after boot.
pub fn init_levels() {
    let kv = Kv::load(&paths().cfg.join("levels.txt"));
    let v = kv.i("volume", 10) as i32;
    let b = kv.i("brightness", 6) as i32;
    for o in hw::OUTPUTS {
        let def = if o == "hp" { v.min(6) } else { v };
        hw::volume_set_of(o, kv.i(&format!("volume_{o}"), def as i64) as i32);
    }
    hw::volume_set(hw::volume_level());
    hw::brightness_set(b);
}

struct Daemon {
    input: Input,
    /// Leafcia: start of the minute of play being counted (0: no game)
    pet_t: u64,
    lid: Option<fs::File>,
    output: &'static str,
    jack: Option<fs::File>,
    sigfd: i32,
    st: theme::Settings,
    dimmed: bool,
    power_down: Option<u64>,
    menu_down: Option<u64>,
    ignore_power_until: u64,
    bat_t: u64,
    persist_t: u64,
    kill_at: Option<(i32, u64)>,
    menu: Option<GameMenu>,
    /// MENU went down with nothing else pressed (a candidate for the in-game menu)
    menu_clean: bool,
    low_warned: bool,
    /// screen off while music keeps playing (since when)
    screen_off: Option<u64>,
}

fn open_lid() -> Option<fs::File> {
    for p in ["/dev/input/event1.disabled", "/dev/input/lid"] {
        if let Ok(f) = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(p) {
            return Some(f);
        }
    }
    None
}

fn open_jack() -> Option<fs::File> {
    let g = Path::new("/sys/class/gpio/gpio150");
    if !g.exists() {
        return None;
    }
    write_str(&g.join("edge"), "both");
    fs::File::open(g.join("value")).ok()
}

fn drain(f: &mut fs::File) {
    let mut buf = [0u8; 512];
    while let Ok(n) = f.read(&mut buf) {
        if n == 0 {
            break;
        }
    }
}

/// The boot logo is being written (bootlogo.sh, started from Settings).
fn flashing() -> bool {
    std::fs::read_to_string(paths().tmp.join("busy")).is_ok_and(|s| s.trim() == "bootlogo")
}

impl Daemon {
    fn idle_limits(&self) -> (Option<u64>, Option<u64>) {
        // (dim_after_ms, sleep_after_ms)
        if Path::new(&paths().tmp.join("busy")).exists() {
            return (None, None);
        }
        if game_pid().is_some() {
            let s = self.st.game_sleep_min as u64 * 60_000;
            if s == 0 {
                return (None, None);
            }
            (Some(s.saturating_sub(30_000).max(10_000)), Some(s))
        } else {
            let d = (self.st.dim_sec > 0).then(|| self.st.dim_sec as u64 * 1000);
            let s = (self.st.sleep_min > 0).then(|| self.st.sleep_min as u64 * 60_000);
            (d, s)
        }
    }

    fn undim(&mut self) {
        if self.dimmed {
            self.dimmed = false;
            hw::brightness_apply(hw::brightness_level(), false);
        }
    }

    /// Every way to sleep (power key, lid, idle, the UI's sleep) ends here. With
    /// music playing only the screen goes off and the music goes on.
    fn suspend(&mut self) {
        // writing the boot partition: no sleep, no lid, until it's done
        if flashing() {
            return;
        }
        if hw::music_active() {
            self.screen_off();
            return;
        }
        let was_off = self.screen_off.take().is_some();
        let _ = fs::remove_file(paths().tmp.join("screen_off"));
        self.real_suspend();
        if was_off {
            // awake again: the launcher draws again (it stopped while the screen was off)
            notify_ui();
        }
    }

    fn screen_off(&mut self) {
        if self.screen_off.is_some() {
            return;
        }
        crate::logln!("screen off, music on");
        hw::backlight_power(false);
        write_str(&paths().tmp.join("screen_off"), "1");
        self.screen_off = Some(now_ms());
        notify_ui();
    }

    fn screen_on(&mut self) {
        if self.screen_off.take().is_none() {
            return;
        }
        crate::logln!("screen on");
        let _ = fs::remove_file(paths().tmp.join("screen_off"));
        hw::backlight_power(true);
        hw::brightness_apply(hw::brightness_level(), false);
        self.dimmed = false;
        self.input.last_activity = now_ms();
        self.ignore_power_until = now_ms() + 300;
        notify_ui();
    }

    fn real_suspend(&mut self) {
        crate::logln!("suspend");
        persist_levels();
        let wifi = self.st.wifi;
        hw::mute(true);
        hw::backlight_power(false);
        if wifi {
            let _ = std::process::Command::new("sh").arg(paths().sys.join("bin/wifi.sh")).arg("off").status();
        }
        unsafe { libc::sync() };
        let _ = fs::write("/sys/power/mem_sleep", "deep");
        // Charger events wake the SoC; on a clamshell a real wake means the lid is open,
        // so go back to sleep while it stays closed (same logic as NextUI's script).
        for _ in 0..5 {
            let t0 = now_epoch();
            let mut ok;
            loop {
                ok = fs::write("/sys/power/state", "mem").is_ok();
                if !ok || hw::lid_open() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
                if hw::lid_open() {
                    break;
                }
                crate::logln!("woke with lid closed, sleeping again");
            }
            if ok || now_epoch() - t0 > 5 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        crate::logln!("resume");
        hw::backlight_power(true);
        hw::volume_apply(hw::volume_level());
        if wifi {
            let _ = std::process::Command::new("sh").arg(paths().sys.join("bin/wifi.sh")).arg("on").spawn();
        }
        self.after_wake();
    }

    fn after_wake(&mut self) {
        // swallow the wake-up press and anything queued while asleep
        let _ = self.input.read();
        if let Some(l) = self.lid.as_mut() {
            drain(l);
        }
        self.ignore_power_until = now_ms() + 800;
        self.power_down = None;
        self.menu_down = None;
        self.dimmed = false;
        self.input.last_activity = now_ms();
        self.bat_t = 0;
        // the launcher puts the lock up (if it's on)
        write_str(&paths().tmp.join("woke"), "1");
        notify_ui();
    }

    fn shutdown(&mut self, why: &str) -> ! {
        // never cut the power in the middle of writing the boot partition
        let t0 = now_ms();
        while flashing() && now_ms() - t0 < 120_000 {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        crate::logln!("shutdown: {why}");
        persist_levels();
        write_str(&paths().tmp.join("poweroff"), "1");
        if let Some(pid) = game_pid() {
            unsafe { libc::kill(-pid, libc::SIGTERM) };
            for _ in 0..30 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if game_pid().is_none() {
                    break;
                }
            }
            unsafe { libc::kill(-pid, libc::SIGKILL) };
        }
        if let Some(pid) = pid_alive("ui.pid") {
            unsafe { libc::kill(pid, libc::SIGTERM) };
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        goodbye_screen(why);
        hw::mute(true);
        unsafe { libc::sync() };
        // a clean card: read-only before the power goes (keeps FAT's dirty flag off)
        let _ = std::process::Command::new("mount").args(["-o", "remount,ro", "/mnt/SDCARD"]).status();
        let _ = std::process::Command::new("poweroff").status();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    }

    fn open_menu(&mut self) {
        let Some(pid) = game_pid() else { return };
        if let Some(m) = GameMenu::open(pid, &self.st) {
            self.input.grab_pad(true);
            hw::play("select");
            self.menu = Some(m);
        }
    }

    /// Close the menu. The pad stays grabbed until every key is up, so the
    /// game never sees half of a press.
    fn close_menu(&mut self) {
        let Some(m) = self.menu.take() else { return };
        let t = now_ms();
        while self.input.any_held() && now_ms() - t < 1500 {
            let mut fds = self.input.fds();
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 50) };
            let _ = self.input.read();
        }
        self.input.grab_pad(false);
        m.close();
    }

    fn menu_key(&mut self, ev: &crate::input::Ev) {
        let Some(m) = self.menu.as_mut() else { return };
        match m.key(ev) {
            gamemenu::Action::None => {}
            gamemenu::Action::Resume => {
                hw::play("back");
                self.close_menu();
            }
            gamemenu::Action::Sleep => {
                self.suspend();
                if let Some(m) = self.menu.as_mut() {
                    m.redraw();
                }
            }
            gamemenu::Action::Quit => {
                self.close_menu();
                self.kill_game();
            }
        }
    }

    fn vibrate(&self, pattern: &[u64]) {
        let g = Path::new("/sys/class/gpio/gpio20/value");
        for (i, ms) in pattern.iter().enumerate() {
            write_str(g, if i % 2 == 0 { "1" } else { "0" });
            std::thread::sleep(std::time::Duration::from_millis(*ms));
        }
        write_str(g, "0");
    }

    fn kill_game(&mut self) {
        if let Some(pid) = game_pid() {
            crate::logln!("menu hold: closing game {pid}");
            hw::play("back");
            unsafe { libc::kill(-pid, libc::SIGTERM) };
            unsafe { libc::kill(pid, libc::SIGTERM) };
            self.kill_at = Some((pid, now_ms() + 2500));
        }
    }

    /// A berry for Leafcia for every minute a game runs and the pad was really
    /// used in it (not paused in the menu, not left alone).
    fn pet_tick(&mut self) {
        if game_pid().is_none() {
            self.pet_t = 0;
            return;
        }
        let now = now_ms();
        if self.pet_t == 0 {
            self.pet_t = now;
            return;
        }
        while now - self.pet_t >= 60_000 {
            self.pet_t += 60_000;
            if self.menu.is_none() && self.screen_off.is_none() && now - self.input.last_activity < 60_000 {
                crate::pet::earn_minute();
            }
        }
    }

    fn deadline(&self) -> i32 {
        let now = now_ms();
        let mut t: u64 = 60_000;
        if let Some(p) = self.power_down {
            t = t.min((p + POWER_HOLD_MS).saturating_sub(now));
        }
        if let Some(m) = self.menu_down {
            t = t.min((m + MENU_HOLD_MS).saturating_sub(now));
        }
        if let Some((_, k)) = self.kill_at {
            t = t.min(k.saturating_sub(now));
        }
        let (dim, sleep) = self.idle_limits();
        let idle = now.saturating_sub(self.input.last_activity);
        if let Some(d) = dim {
            if !self.dimmed {
                t = t.min(d.saturating_sub(idle));
            }
        }
        if let Some(s) = sleep {
            t = t.min(s.saturating_sub(idle));
        }
        if self.screen_off.is_some() {
            t = t.min(5_000); // to notice when the music stops
        }
        if let Some(r) = self.input.repeat_timeout() {
            t = t.min(r);
        }
        t = t.min((self.bat_t + 60_000).saturating_sub(now));
        (t + 5).min(60_000) as i32
    }

    fn run(&mut self) -> ! {
        loop {
            let mut fds = self.input.fds();
            let n_in = fds.len();
            fds.push(libc::pollfd { fd: self.sigfd, events: libc::POLLIN, revents: 0 });
            if let Some(l) = &self.lid {
                fds.push(libc::pollfd { fd: l.as_raw_fd(), events: libc::POLLIN, revents: 0 });
            }
            let jack_idx = fds.len();
            if let Some(j) = &self.jack {
                fds.push(libc::pollfd { fd: j.as_raw_fd(), events: libc::POLLPRI | libc::POLLERR, revents: 0 });
            }
            let mut timeout = self.deadline();
            if self.pet_t != 0 {
                timeout = if timeout < 0 { 30_000 } else { timeout.min(30_000) };
            }
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout) };

            // signals
            if fds[n_in].revents & libc::POLLIN != 0 {
                let mut si: libc::signalfd_siginfo = unsafe { std::mem::zeroed() };
                while unsafe { libc::read(self.sigfd, &mut si as *mut _ as *mut _, std::mem::size_of::<libc::signalfd_siginfo>()) } > 0 {
                    match si.ssi_signo as i32 {
                        libc::SIGUSR1 => self.suspend(),
                        libc::SIGUSR2 => {
                            theme::load_settings();
                            self.st = theme::settings();
                            crate::i18n::set_lang(&self.st.lang);
                        }
                        libc::SIGTERM | libc::SIGINT => {
                            persist_levels();
                            let _ = fs::remove_file(paths().tmp.join("daemon.pid"));
                            std::process::exit(0);
                        }
                        _ => {}
                    }
                }
            }
            self.pet_tick();
            // lid
            if let Some(l) = self.lid.as_mut() {
                drain(l);
            }
            let lid_event = self.lid.is_some() && fds.get(n_in + 1).is_some_and(|f| f.revents != 0);
            if lid_event && hw::lid_open() {
                self.screen_on();
            }
            if self.st.lid_sleep && !hw::lid_open() && lid_event {
                self.suspend();
                continue;
            }
            // the music stopped while the screen was off: sleep for real
            if let Some(t0) = self.screen_off {
                if !hw::music_active() && now_ms().saturating_sub(t0) > 30_000 {
                    self.suspend();
                    continue;
                }
            }
            // headphone jack
            if let Some(j) = self.jack.as_mut() {
                if fds.get(jack_idx).is_some_and(|f| f.revents != 0) {
                    let _ = j.seek(std::io::SeekFrom::Start(0));
                    let mut b = [0u8; 8];
                    let _ = j.read(&mut b);
                }
            }
            // headphones, speaker or a DAC: each output has its own volume
            let out = hw::output_now();
            if out != self.output {
                self.output = out;
                hw::volume_apply(hw::volume_level());
            }
            // keys
            let now = now_ms();
            let ui = ui_running();
            for ev in self.input.read() {
                if self.screen_off.is_some() && ev.key != Key::Power {
                    continue; // in a pocket or bag: only the power key wakes the screen
                }
                self.undim();
                if self.menu.is_some() && !matches!(ev.key, Key::Power | Key::VolUp | Key::VolDown) {
                    self.menu_key(&ev);
                    continue;
                }
                match ev.key {
                    Key::Power => {
                        if now < self.ignore_power_until {
                            continue;
                        }
                        if ev.pressed && !ev.repeat {
                            self.power_down = Some(now);
                        } else if !ev.pressed {
                            if self.power_down.take().is_some() {
                                if self.screen_off.is_some() {
                                    self.screen_on();
                                } else {
                                    self.suspend();
                                }
                            }
                        }
                    }
                    Key::VolUp | Key::VolDown if !ui && ev.pressed => {
                        let d = if ev.key == Key::VolUp { 1 } else { -1 };
                        if self.input.held(Key::Menu) {
                            hw::brightness_set(hw::brightness_level() + d);
                            self.menu_down = None; // it was a combo, not a hold
                        } else {
                            hw::volume_set(hw::volume_level() + d);
                        }
                        self.persist_t = now + 4000;
                        self.menu_clean = false;
                        if let Some(m) = self.menu.as_mut() {
                            m.levels_changed();
                        }
                    }
                    Key::Menu if ev.repeat => {}
                    Key::Menu => {
                        if ev.pressed {
                            let in_game = !ui && game_pid().is_some();
                            self.menu_down = in_game.then_some(now);
                            self.menu_clean = in_game;
                        } else {
                            // short, clean press in a game: the in-game menu
                            let short = self.menu_down.take().is_some();
                            if short && self.menu_clean && self.st.ingame_menu && !ui {
                                self.open_menu();
                            }
                            self.menu_clean = false;
                        }
                    }
                    _ => {
                        if ev.pressed {
                            self.menu_down = None;
                            self.menu_clean = false;
                        }
                    }
                }
            }
            let now = now_ms();
            if let Some(p) = self.power_down {
                if now >= p + POWER_HOLD_MS {
                    self.shutdown("power button");
                }
            }
            if let Some(m) = self.menu_down {
                if now >= m + MENU_HOLD_MS {
                    self.menu_down = None;
                    self.menu_clean = false;
                    self.kill_game();
                }
            }
            if let Some((pid, t)) = self.kill_at {
                if now >= t {
                    if game_pid() == Some(pid) {
                        unsafe { libc::kill(-pid, libc::SIGKILL) };
                        unsafe { libc::kill(pid, libc::SIGKILL) };
                    }
                    self.kill_at = None;
                }
            }
            if self.persist_t != 0 && now >= self.persist_t {
                self.persist_t = 0;
                persist_levels();
            }
            // idle
            let (dim, sleep) = self.idle_limits();
            let idle = now.saturating_sub(self.input.last_activity);
            if let Some(s) = sleep.filter(|_| self.screen_off.is_none()) {
                if idle >= s {
                    self.suspend();
                    continue;
                }
            }
            if let Some(d) = dim {
                if idle >= d && !self.dimmed {
                    self.dimmed = true;
                    hw::brightness_apply(hw::brightness_level(), true);
                }
            }
            // battery
            if now >= self.bat_t + 60_000 {
                self.bat_t = now;
                let (pct, chg) = hw::battery();
                // low battery while playing: two short buzzes (the launcher shows a toast)
                if !chg && pct <= self.st.low_battery && pct > 3 {
                    if !self.low_warned && game_pid().is_some() && !ui_running() {
                        crate::logln!("battery low: {pct}%");
                        self.vibrate(&[180, 140, 180]);
                    }
                    self.low_warned = true;
                } else if chg || pct > self.st.low_battery + 2 {
                    self.low_warned = false;
                }
                if pct <= 3 && !chg && pct >= 0 {
                    // read twice: the gauge sometimes reports a single bogus sample
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    let (p2, c2) = hw::battery();
                    if p2 <= 3 && !c2 {
                        self.shutdown("battery");
                    }
                }
                persist_levels();
            }
        }
    }
}

/// Last frame before the screen goes dark.
fn goodbye_screen(why: &str) {
    if !crate::text::init(&paths().res) {
        return;
    }
    let mut d = crate::display::Display::open(false);
    let mut s = crate::gfx::Surface::load_qoi(&paths().sys.join("data/splash.qoi"))
        .or_else(|| crate::gfx::Surface::load_qoi(&paths().res.join("splash.qoi")))
        .unwrap_or_else(|| crate::gfx::Surface::new(crate::W, crate::H));
    let msg = if why == "battery" { crate::t!("power.battery_empty") } else { crate::t!("power.goodbye") };
    crate::text::draw_center(&mut s, crate::text::Face::Body, 15, crate::gfx::rect(0, 420, crate::W, 24), msg, 0xFFC8C4D0);
    d.present(&s);
    std::thread::sleep(std::time::Duration::from_millis(700));
}

pub fn run() -> i32 {
    let p = paths();
    write_str(&p.tmp.join("daemon.pid"), &std::process::id().to_string());
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for s in [libc::SIGUSR1, libc::SIGUSR2, libc::SIGTERM, libc::SIGINT] {
            libc::sigaddset(&mut set, s);
        }
        libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        let fd = libc::signalfd(-1, &set, libc::SFD_NONBLOCK | libc::SFD_CLOEXEC);
        let mut d = Daemon {
            input: Input::new(false),
            pet_t: 0,
            lid: open_lid(),
            output: hw::output_now(),
            jack: open_jack(),
            sigfd: fd,
            st: theme::settings(),
            dimmed: false,
            power_down: None,
            menu_down: None,
            ignore_power_until: 0,
            bat_t: now_ms(),
            persist_t: 0,
            kill_at: None,
            menu: None,
            menu_clean: false,
            low_warned: false,
            screen_off: None,
        };
        crate::logln!("daemon: lid={} jack={}", d.lid.is_some(), d.jack.is_some());
        let _ = read_string(&p.tmp.join("daemon.pid"));
        d.run()
    }
}
