//! On-screen keyboard (for Wi-Fi passwords). D-pad moves, A types,
//! B deletes, X shift, Y space, START done, MENU cancels. L1/R1 toggle
//! symbols and accented letters.
use super::App;
use crate::anim::{Anim, SPATIAL};
use crate::gfx::{alpha, rect, Rect, Surface};
use crate::icons as ic;
use crate::input::Key;
use crate::text::{self, Face};
use crate::widgets as w;
use crate::{hw, H, W};

#[derive(Clone, Debug)]
pub enum Target {
    WifiPsk(String),
    StoreSearch,
}

#[derive(Clone, Copy, PartialEq)]
enum Layer {
    Letters,
    Symbols,
    Accents,
}

const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl'", "zxcvbnm,.-"];
const SYMBOLS: [&str; 4] = ["!@#$%^&*()", "~`|\\/<>{}[", "_+=;:\"?€£]", "¡¿§°¤¥µ¬¦·"];
const ACCENTS: [&str; 4] = ["ąćęłńóśźżä", "öüßàáâãåæç", "èéêëìíîïñò", "ôõøùúûýÿčř"];
const SPECIAL: [(&str, char); 5] = [("shift", ic::KEYBOARD_CAPSLOCK), ("layer", ic::TEXT_FIELDS), ("space", ic::SPACE_BAR), ("back", ic::BACKSPACE), ("done", ic::KEYBOARD_RETURN)];

pub struct Keyboard {
    pub title: String,
    pub sub: String,
    pub text: String,
    pub target: Target,
    pub min_len: usize,
    row: usize,
    col: usize,
    shift: bool,
    layer: Layer,
    anim: Anim,
}

impl Keyboard {
    pub fn new(title: &str, sub: &str, target: Target, min_len: usize) -> Keyboard {
        let mut anim = Anim::new(0.0, SPATIAL, 0.003);
        anim.to(1.0);
        Keyboard { title: title.into(), sub: sub.into(), text: String::new(), target, min_len, row: 1, col: 0, shift: false, layer: Layer::Letters, anim }
    }
    pub fn step(&mut self, dt: f32) -> bool {
        self.anim.step(dt)
    }
    fn rows(&self) -> [&'static str; 4] {
        match self.layer {
            Layer::Letters => LETTERS,
            Layer::Symbols => SYMBOLS,
            Layer::Accents => ACCENTS,
        }
    }
    fn char_at(&self, r: usize, c: usize) -> Option<char> {
        let ch = self.rows()[r].chars().nth(c)?;
        Some(if self.shift { ch.to_uppercase().next().unwrap_or(ch) } else { ch })
    }
    fn cols(&self, r: usize) -> usize {
        if r == 4 {
            SPECIAL.len()
        } else {
            self.rows()[r].chars().count()
        }
    }
    fn type_char(&mut self, ch: char) {
        if self.text.chars().count() < 63 {
            self.text.push(ch);
        }
    }
}

fn key_rect(r: usize, c: usize, top: i32) -> Rect {
    let kw = 56;
    let kh = 46;
    let gap = 6;
    let x0 = (W - (10 * kw + 9 * gap)) / 2;
    if r == 4 {
        // shift, layer, [space wide], backspace, done
        let widths = [kw + 20, kw + 20, 5 * kw + 4 * gap - 40 - 2 * gap, kw + 20, 2 * kw + gap - 20];
        let mut x = x0;
        for (i, wd) in widths.iter().enumerate() {
            if i == c {
                return rect(x, top + 4 * (kh + gap), *wd, kh);
            }
            x += wd + gap;
        }
    }
    rect(x0 + c as i32 * (kw + gap), top + r as i32 * (kh + gap), kw, kh)
}

impl App {
    pub(super) fn key_keyboard(&mut self, k: Key) {
        let Some(kb) = self.kb.as_mut() else { return };
        let (r, c) = (kb.row, kb.col);
        match k {
            Key::Up if r > 0 => {
                kb.row -= 1;
                kb.col = map_col(r, c, kb.row, kb);
            }
            Key::Down if r < 4 => {
                kb.row += 1;
                kb.col = map_col(r, c, kb.row, kb);
            }
            Key::Left => kb.col = if c == 0 { kb.cols(r) - 1 } else { c - 1 },
            Key::Right => kb.col = (c + 1) % kb.cols(r),
            Key::X => kb.shift = !kb.shift,
            Key::Y => kb.type_char(' '),
            Key::L1 => kb.layer = if kb.layer == Layer::Symbols { Layer::Letters } else { Layer::Symbols },
            Key::R1 => kb.layer = if kb.layer == Layer::Accents { Layer::Letters } else { Layer::Accents },
            Key::B => {
                kb.text.pop();
            }
            Key::Menu => {
                self.kb = None;
                hw::play("back");
                return;
            }
            Key::Start => return self.keyboard_done(),
            Key::A => {
                if r == 4 {
                    match SPECIAL[c].0 {
                        "shift" => kb.shift = !kb.shift,
                        "layer" => {
                            kb.layer = match kb.layer {
                                Layer::Letters => Layer::Symbols,
                                Layer::Symbols => Layer::Accents,
                                Layer::Accents => Layer::Letters,
                            }
                        }
                        "space" => kb.type_char(' '),
                        "back" => {
                            kb.text.pop();
                        }
                        _ => return self.keyboard_done(),
                    }
                } else if let Some(ch) = kb.char_at(r, c) {
                    kb.type_char(ch);
                    if kb.shift && kb.layer == Layer::Letters {
                        kb.shift = false;
                    }
                }
            }
            _ => return,
        }
        hw::play("nav");
    }

    fn keyboard_done(&mut self) {
        let Some(kb) = self.kb.as_ref() else { return };
        if kb.text.chars().count() < kb.min_len {
            hw::play("error");
            let n = kb.min_len;
            self.toast(t!("kb.too_short", n));
            return;
        }
        let kb = self.kb.take().unwrap();
        hw::play("confirm");
        match kb.target {
            Target::WifiPsk(ssid) => self.net.wifi_connect(&ssid, Some(kb.text)),
            Target::StoreSearch => self.store_search(kb.text),
        }
    }

    pub(super) fn draw_keyboard(&mut self, fb: &mut Surface) {
        let th = self.th.clone();
        let Some(kb) = self.kb.as_ref() else { return };
        let t = kb.anim.v.clamp(0.0, 1.2);
        w::scrim(fb, (t.min(1.0) * 150.0) as i32);
        let sheet_h = 404;
        let y = H - (sheet_h as f32 * t) as i32;
        let sheet = rect(0, y, W, sheet_h + 40);
        w::panel4(fb, sheet, w::rads([28.0, 28.0, 0.0, 0.0]), th.sc_low);
        // field
        text::draw_base(fb, Face::Title, 17, 26, y + 34, &kb.title, th.on_surface, W - 52);
        let field = rect(20, y + 46, W - 40, 50);
        w::panel(fb, field, w::rad(16.0), th.sc_highest);
        let shown = if kb.text.is_empty() { kb.sub.clone() } else { kb.text.clone() };
        let col = if kb.text.is_empty() { th.on_surface_variant } else { th.on_surface };
        let s = tail_fit(&shown, field.w - 50);
        let tw = text::draw_base(fb, Face::Body, 18, field.x + 18, field.cy() + 6, &s, col, field.w - 50);
        if !kb.text.is_empty() || true {
            let cx = if kb.text.is_empty() { field.x + 17 } else { field.x + 18 + tw + 2 };
            fb.fill(rect(cx, field.cy() - 12, 2, 24), th.primary);
        }
        let count = kb.text.chars().count();
        if kb.min_len > 0 {
            let c = format!("{count}");
            text::draw_right(fb, Face::Label, 13, field.x + field.w - 14, field.cy() + 5, &c, if count >= kb.min_len { th.primary } else { th.on_surface_variant });
        }
        // keys
        let top = y + 110;
        for r in 0..5 {
            for c in 0..kb.cols(r) {
                let kr = key_rect(r, c, top);
                let sel = r == kb.row && c == kb.col;
                let special = r == 4;
                let (bg, fg) = if sel {
                    (th.primary, th.on_primary)
                } else if special {
                    let on = (c == 0 && kb.shift) || (c == 1 && kb.layer != Layer::Letters);
                    if on { (th.tertiary_container, th.on_tertiary_container) } else { (th.secondary_container, th.on_secondary_container) }
                } else {
                    (th.sc_highest, th.on_surface)
                };
                fb.rrect1(kr, w::rad(if sel { 18.0 } else { 12.0 }), bg);
                if special {
                    let (name, glyph) = SPECIAL[c];
                    if name == "layer" {
                        let l = match kb.layer {
                            Layer::Letters => "?123",
                            Layer::Symbols => "àé",
                            Layer::Accents => "abc",
                        };
                        text::draw_center(fb, Face::Label, 15, kr, l, fg);
                    } else {
                        text::icon(fb, true, 22, kr.cx(), kr.cy(), glyph, fg);
                    }
                } else if let Some(ch) = kb.char_at(r, c) {
                    text::draw_center(fb, Face::Title, 19, kr, &ch.to_string(), fg);
                }
            }
        }
        if t > 0.98 {
            let hints = [("A", t!("kb.type")), ("B", t!("kb.delete")), ("X", t!("kb.shift")), ("Y", t!("kb.space")), ("START", t!("kb.done"))];
            let hw_ = w::hints_bar_width(&hints);
            let r = rect((W - hw_) / 2, H - 6 - w::HINT_H, hw_, w::HINT_H);
            let _ = alpha(0, 0);
            w::hints_content(fb, r, &hints, &th);
        }
    }
}

/// Keep the end of a long string visible (where the cursor is).
fn tail_fit(s: &str, maxw: i32) -> String {
    if text::measure(Face::Body, 18, s) <= maxw {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    for start in 0..chars.len() {
        let t: String = std::iter::once('…').chain(chars[start..].iter().copied()).collect();
        if text::measure(Face::Body, 18, &t) <= maxw {
            return t;
        }
    }
    String::new()
}

/// Moving between the letter rows and the special row: keep the x position.
fn map_col(from_r: usize, from_c: usize, to_r: usize, kb: &Keyboard) -> usize {
    let fr = key_rect(from_r, from_c, 0);
    let x = fr.cx();
    (0..kb.cols(to_r)).min_by_key(|&c| (key_rect(to_r, c, 0).cx() - x).abs()).unwrap_or(0)
}
