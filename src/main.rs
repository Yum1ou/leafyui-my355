//! LeafyUI — a small launcher OS for the Miyoo Flip that runs PortMaster ports natively.
#[macro_use]
mod i18n;
mod bootart;
mod bootimg;
mod emu;
mod pet;
mod store;
mod petart;
mod anim;
mod audio;
mod assets;
mod daemon;
mod display;
mod folders;
mod fonts;
mod gamemenu;
mod gfx;
mod glass;
mod hw;
mod icons;
mod input;
mod importer;
mod installer;
mod library;
mod livewall;
mod music;
mod net;
mod palettes;
mod sim;
mod text;
mod theme;
mod ui;
mod util;
mod walls;
mod widgets;

pub const W: i32 = 640;
pub const H: i32 = 480;

fn session(args: &[String]) -> i32 {
    use std::ffi::CString;
    if args.len() < 2 {
        return usage();
    }
    let pidfile = std::path::PathBuf::from(&args[0]);
    let cargs: Vec<CString> = args[1..].iter().map(|a| CString::new(a.as_str()).unwrap()).collect();
    let mut argv: Vec<*const libc::c_char> = cargs.iter().map(|c| c.as_ptr()).collect();
    argv.push(std::ptr::null());
    unsafe {
        let pid = libc::fork();
        if pid == 0 {
            libc::setsid();
            let _ = std::fs::write(&pidfile, libc::getpid().to_string());
            libc::execvp(argv[0], argv.as_ptr());
            libc::_exit(127);
        }
        if pid < 0 {
            return 126;
        }
        let mut status = 0;
        while libc::waitpid(pid, &mut status, 0) < 0 && *libc::__errno_location() == libc::EINTR {}
        // stragglers (gptokeyb, audio helpers) die with the game
        libc::kill(-pid, libc::SIGKILL);
        let _ = std::fs::remove_file(&pidfile);
        if libc::WIFEXITED(status) {
            libc::WEXITSTATUS(status)
        } else {
            128 + libc::WTERMSIG(status)
        }
    }
}

fn usage() -> i32 {
    eprintln!("leafyui <ui|daemon|install|splash|make-splash|cpu PROFILE|levels|meta|session PIDFILE CMD..> [--root DIR] [--host] [--sim SCRIPT]");
    2
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut cmd = String::new();
    let mut root = "/mnt/SDCARD".to_string();
    let mut host = false;
    let mut sim = None;
    let mut rest = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => root = args.next().unwrap_or(root),
            "--host" => host = true,
            "--sim" => {
                sim = args.next();
                host = true;
            }
            _ if cmd.is_empty() => cmd = a,
            _ => rest.push(a),
        }
    }
    util::init_paths(&root, host);
    let p = util::paths();
    for d in [&p.cfg, &p.meta, &p.ports, &p.logs] {
        let _ = std::fs::create_dir_all(d);
    }
    theme::load_settings();
    let st = theme::settings();
    i18n::set_lang(&st.lang);
    if matches!(cmd.as_str(), "ui" | "install") {
        folders::sync();
    }
    let code = match cmd.as_str() {
        "ui" => {
            if !text::init(&p.res) {
                eprintln!("fonts missing in {}", p.res.display());
                std::process::exit(3);
            }
            ui::run(sim)
        }
        "daemon" => daemon::run(),
        "install" => installer::cli(),
        // the themed splash written by the UI, else the stock one
        "bootimg" => {
            // leafyui bootimg CUR NEW LIMIT: CUR with LeafyUI's logo and charging pictures
            if !text::init(&p.res) || rest.len() < 3 {
                eprintln!("bootimg: fonts missing or usage: bootimg CUR NEW LIMIT");
                std::process::exit(2);
            }
            let st = theme::settings();
            let mut th = theme::current(&st);
            if !th.dark {
                // the screen around the pictures is black: dark colors read there
                th = theme::build(th.seed, &st.variant, theme::ThemeMode::Dark, 0);
            }
            widgets::set_logo_flag(&st.pride_logo);
            let limit = rest[2].parse().unwrap_or(0);
            match bootimg::cmd(std::path::Path::new(&rest[0]), std::path::Path::new(&rest[1]), limit, &th) {
                Ok(n) => {
                    println!("bootimg: {n} pictures");
                    0
                }
                Err(e) => {
                    eprintln!("bootimg: {e}");
                    println!("FAIL: {e}");
                    1
                }
            }
        }
        // Leafcia in her moods, for a look on the host
        "pet-shot" if host => {
            let th = theme::current(&theme::settings());
            let mut fb = gfx::Surface::new(W, H);
            fb.fill(gfx::rect(0, 0, W, H), 0xFF000000 | th.surface);
            let faces = [petart::Face::Open, petart::Face::Happy, petart::Face::Sad, petart::Face::Asleep];
            for (i, f) in faces.iter().enumerate() {
                let mut pose = petart::idle_pose(1000, *f);
                pose.tail = [0.0, 0.12, -0.1, 0.05][i];
                petart::draw(&mut fb, 80.0 + i as f32 * 160.0, 130.0, 150.0, &pose, &th);
            }
            petart::draw(&mut fb, 200.0, 360.0, 220.0, &petart::idle_pose(500, petart::Face::Open), &th);
            petart::draw(&mut fb, 470.0, 380.0, 90.0, &petart::idle_pose(500, petart::Face::Open), &th);
            let mut d = display::Display::open(true);
            d.present(&fb);
            d.screenshot_png(std::path::Path::new(rest.first().map(|s| s.as_str()).unwrap_or("/tmp/pet.png")));
            0
        }
        "gamemenu-shot" if host => {
            gamemenu::GameMenu::preview(&theme::settings(), std::path::Path::new(rest.first().map(|s| s.as_str()).unwrap_or("/tmp/gamemenu.png")));
            0
        }
        "splash" => {
            let mut d = display::Display::open(host);
            let s = gfx::Surface::load_qoi(&p.sys.join("data/splash.qoi"))
                .or_else(|| gfx::Surface::load_qoi(&p.res.join("splash.qoi")))
                .unwrap_or_else(|| gfx::Surface::new(W, H));
            d.present(&s);
            0
        }
        // regenerate the stock splash (build step on the host)
        "make-splash" => {
            if !text::init(&p.res) {
                std::process::exit(3);
            }
            let th = theme::build(theme::DEFAULT_SEED, "expressive", theme::ThemeMode::Dark, 0);
            let s = ui::render_splash(&th);
            let _ = s.save_qoi(&p.res.join("splash.qoi"));
            0
        }
        // export the stock wallpapers as PNGs into a folder (build step on the host)
        "cpu" => {
            hw::cpu_profile(rest.first().map(|s| s.as_str()).unwrap_or("balanced"));
            0
        }
        // run a game in its own session/process group (so the daemon can close it
        // cleanly, helpers like gptokeyb included); pid goes to PIDFILE
        "session" => session(&rest),
        // a ROM, with LeafyUI's own emulator
        "play" => emu::front::cli(&rest),
        "levels" => {
            daemon::init_levels();
            0
        }
        "meta" => {
            if let Ok(rd) = std::fs::read_dir(&p.ports) {
                for e in rd.flatten() {
                    if e.file_name().to_string_lossy().to_lowercase().ends_with(".sh") {
                        match installer::make_meta(&e.path()) {
                            Ok(t) => println!("{t}"),
                            Err(err) => eprintln!("{}: {err}", e.path().display()),
                        }
                    }
                }
            }
            0
        }
        _ => usage(),
    };
    std::process::exit(code);
}
