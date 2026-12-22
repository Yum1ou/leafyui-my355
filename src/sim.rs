//! Host simulation: scripted key presses and PNG screenshots, for development.
//! Script tokens: a b x y l1 r1 up down left right menu start select volup voldown
//!                shot:NAME   wait:MS   hold:KEY   release:KEY   tap:KEY
//!                sleep:MS (real time, for music and other threads)
use crate::display::Display;
use crate::gfx::Surface;
use crate::input::{Input, Key};
use crate::ui::App;
use crate::util::paths;

fn key(s: &str) -> Option<Key> {
    Some(match s {
        "a" => Key::A,
        "b" => Key::B,
        "x" => Key::X,
        "y" => Key::Y,
        "l1" => Key::L1,
        "r1" => Key::R1,
        "l2" => Key::L2,
        "r2" => Key::R2,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "menu" => Key::Menu,
        "start" => Key::Start,
        "select" => Key::Select,
        "volup" => Key::VolUp,
        "voldown" => Key::VolDown,
        _ => return None,
    })
}

fn settle(app: &mut App, ms: u32) {
    std::thread::sleep(std::time::Duration::from_millis(160)); // debounced background
    let mut t = 0;
    while t < ms {
        if !app.step(1.0 / 60.0) && t > 50 {
            break;
        }
        t += 16;
    }
}

pub fn run(app: &mut App, fb: &mut Surface, disp: &mut Display, input: &mut Input, script: &str) -> i32 {
    let out = paths().tmp.join("shots");
    let _ = std::fs::create_dir_all(&out);
    settle(app, 3000);
    for tok in script.split([' ', ',']).filter(|t| !t.is_empty()) {
        if let Some(name) = tok.strip_prefix("shot:") {
            app.draw(fb);
            disp.present(fb);
            let p = out.join(format!("{name}.png"));
            disp.screenshot_png(&p);
            println!("{}", p.display());
            continue;
        }
        if tok == "micro" {
            use crate::text::{self, Face};
            use crate::gfx::rect;
            let mut tm = |name: &str, f: &mut dyn FnMut(&mut Surface)| {
                let t = std::time::Instant::now();
                for _ in 0..100 {
                    f(fb);
                }
                println!("micro {name}: {:.3} ms", t.elapsed().as_secs_f64() * 10.0);
            };
            let bg = Surface::new(640, 480);
            let desc = "Anarch is extremely small, completely public domain, no-dependency, no-file, portable suckless anarcho-pacifist from-scratch 90s-style Doom clone that runs everywhere, made for the benefit of all living beings";
            tm("copy", &mut |fb| fb.copy_from(&bg));
            tm("scrim", &mut |fb| crate::installer::home_scrim(fb, &crate::theme::build(crate::theme::DEFAULT_SEED, "expressive", crate::theme::ThemeMode::Dark, 0), "row", true));
            tm("wrap desc", &mut |fb| { text::wrap(Some(fb), Face::Body, 15, 32, 380, 576, 3, 21, desc, 0xFFFFFFFF); });
            tm("measure", &mut |_| { text::measure(Face::Body, 15, desc); });
            tm("title", &mut |fb| { text::draw_base(fb, Face::Headline, 34, 32, 244, "Anarch", 0xFFFFFFFF, 576); });
            tm("rrect 600x56", &mut |fb| fb.rrect(rect(20, 100, 600, 56), [24.0, 24.0, 6.0, 6.0], 0xFF443344));
            tm("ring 144", &mut |fb| fb.ring(rect(20, 50, 144, 144), 31.0, 3.0, 0xFFFFFFFF));
            tm("icon glyph", &mut |fb| text::icon(fb, true, 24, 100, 100, crate::icons::SETTINGS, 0xFFFFFFFF));
            tm("mix", &mut |fb| fb.mix_from(&bg, &bg, 0.5));
            continue;
        }
        if tok == "bench" {
            let t = std::time::Instant::now();
            for _ in 0..120 {
                app.dirty = true;
                app.draw(fb);
            }
            let d = t.elapsed().as_secs_f64() * 1000.0 / 120.0;
            let t2 = std::time::Instant::now();
            for _ in 0..120 {
                disp.present(fb);
            }
            let p = t2.elapsed().as_secs_f64() * 1000.0 / 120.0;
            println!("bench: draw {d:.2} ms, present {p:.2} ms per frame");
            continue;
        }
        if let Some(ms) = tok.strip_prefix("wait:") {
            settle(app, ms.parse().unwrap_or(500));
            continue;
        }
        if let Some(ms) = tok.strip_prefix("sleep:") {
            let end = crate::util::now_ms() + ms.parse::<u64>().unwrap_or(500);
            while crate::util::now_ms() < end {
                app.step(1.0 / 60.0);
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            continue;
        }
        // tap:KEY presses without letting everything settle (to catch animations)
        if let Some(k) = tok.strip_prefix("tap:").and_then(key) {
            app.draw(fb);
            input.push(k, true);
            for ev in input.read() {
                app.handle(ev, input, fb);
            }
            input.push(k, false);
            for ev in input.read() {
                app.handle(ev, input, fb);
            }
            continue;
        }
        if let Some(k) = tok.strip_prefix("hold:").and_then(key) {
            input.push(k, true);
            for ev in input.read() {
                app.handle(ev, input, fb);
            }
            continue;
        }
        if let Some(k) = tok.strip_prefix("release:").and_then(key) {
            input.push(k, false);
            for ev in input.read() {
                app.handle(ev, input, fb);
            }
            continue;
        }
        let Some(k) = key(tok) else {
            eprintln!("sim: unknown token {tok}");
            continue;
        };
        // render the current frame first: overlays snapshot what's on screen
        app.draw(fb);
        input.push(k, true);
        for ev in input.read() {
            app.handle(ev, input, fb);
        }
        input.push(k, false);
        for ev in input.read() {
            app.handle(ev, input, fb);
        }
        settle(app, 1500);
        if app.exit().is_some() {
            println!("exit requested");
        }
    }
    0
}
