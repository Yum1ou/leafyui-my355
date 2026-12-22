//! evdev input. Buttons come only from the virtual "Xbox 360 Controller" pad that
//! miyoo_inputd creates (the gpio-keys device reports the same buttons again —
//! reading both is what caused double presses before). Volume/power keys come
//! from the other devices.
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Key {
    A,
    B,
    X,
    Y,
    L1,
    R1,
    L2,
    R2,
    Select,
    Start,
    Menu,
    Up,
    Down,
    Left,
    Right,
    Power,
    VolUp,
    VolDown,
}
const NKEYS: usize = 18;
const KEYS: [Key; NKEYS] = [Key::A, Key::B, Key::X, Key::Y, Key::L1, Key::R1, Key::L2, Key::R2, Key::Select, Key::Start, Key::Menu, Key::Up, Key::Down, Key::Left, Key::Right, Key::Power, Key::VolUp, Key::VolDown];
const DEBOUNCE: u64 = 28;

#[derive(Clone, Copy, Debug)]
pub struct Ev {
    pub key: Key,
    pub pressed: bool,
    pub repeat: bool,
}

const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const EV_SW: u16 = 5;
const BTN_SOUTH: u16 = 0x130;
const KEY_POWER: u16 = 116;
const KEY_VOLUMEUP: u16 = 115;
const KEY_VOLUMEDOWN: u16 = 114;

#[repr(C)]
struct InputEvent {
    tv_sec: libc::c_long,
    tv_usec: libc::c_long,
    type_: u16,
    code: u16,
    value: i32,
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct AbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

const fn ioc(dir: u64, ty: u64, nr: u64, size: u64) -> u64 {
    (dir << 30) | (size << 16) | (ty << 8) | nr
}
fn eviocgbit(ev: u64, len: u64) -> u64 {
    ioc(2, b'E' as u64, 0x20 + ev, len)
}
fn eviocgname(len: u64) -> u64 {
    ioc(2, b'E' as u64, 0x06, len)
}
fn eviocgabs(abs: u64) -> u64 {
    ioc(2, b'E' as u64, 0x40 + abs, std::mem::size_of::<AbsInfo>() as u64)
}

pub fn has_bit(bits: &[u8], n: u16) -> bool {
    let i = (n / 8) as usize;
    i < bits.len() && bits[i] & (1 << (n % 8)) != 0
}

#[derive(PartialEq, Clone, Copy)]
pub enum DevKind {
    Pad,
    Sys,
    Lid,
}

pub struct Dev {
    pub f: File,
    pub kind: DevKind,
    pub name: String,
    abs: [AbsInfo; 8],
}

/// Open evdev devices. `want_all` also returns lid switch / raw devices (daemon).
pub fn open_devices(want_lid: bool) -> Vec<Dev> {
    let mut out = Vec::new();
    let mut pads = Vec::new();
    let Ok(rd) = fs::read_dir("/dev/input") else { return out };
    let mut names: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    names.sort();
    for p in names {
        let n = p.file_name().unwrap().to_string_lossy().to_string();
        if !n.starts_with("event") {
            continue;
        }
        let Ok(f) = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(&p) else { continue };
        let fd = f.as_raw_fd();
        let mut name = [0u8; 128];
        unsafe { libc::ioctl(fd, eviocgname(128) as _, name.as_mut_ptr()) };
        let name = String::from_utf8_lossy(&name).trim_end_matches('\0').to_string();
        // the lid's hall sensor sends KEY_POWER on every open/close: never a key
        // source (the daemon reads the lid on its own, from sysfs)
        if n.ends_with(".disabled") || name.to_lowercase().contains("hall") {
            continue;
        }
        let mut keys = [0u8; 96];
        let mut evs = [0u8; 4];
        let mut sws = [0u8; 4];
        unsafe {
            libc::ioctl(fd, eviocgbit(0, 4) as _, evs.as_mut_ptr());
            libc::ioctl(fd, eviocgbit(EV_KEY as u64, 96) as _, keys.as_mut_ptr());
            libc::ioctl(fd, eviocgbit(EV_SW as u64, 4) as _, sws.as_mut_ptr());
        }
        let has_abs = has_bit(&evs, EV_ABS);
        let kind = if has_bit(&keys, BTN_SOUTH) {
            Some((DevKind::Pad, has_abs))
        } else if has_bit(&keys, KEY_POWER) || has_bit(&keys, KEY_VOLUMEUP) || has_bit(&keys, KEY_VOLUMEDOWN) || has_bit(&keys, 1) {
            Some((DevKind::Sys, false))
        } else if want_lid && has_bit(&evs, EV_SW) && has_bit(&sws, 0) {
            Some((DevKind::Lid, false))
        } else {
            None
        };
        let Some((kind, abs)) = kind else { continue };
        let mut d = Dev { f, kind, name: name.clone(), abs: [AbsInfo::default(); 8] };
        if abs {
            for (i, code) in [0u64, 1, 2, 3, 4, 5].iter().enumerate() {
                unsafe { libc::ioctl(fd, eviocgabs(*code) as _, &mut d.abs[i]) };
            }
        }
        crate::logln!("input: {} '{}' {:?}", n, name, match kind { DevKind::Pad => "pad", DevKind::Sys => "keys", DevKind::Lid => "lid" });
        if kind == DevKind::Pad {
            pads.push((abs, d));
        } else {
            out.push(d);
        }
    }
    // prefer the virtual gamepad with analog axes; ignore duplicate pads
    pads.sort_by_key(|(abs, _)| !*abs);
    if let Some((_, d)) = pads.into_iter().next() {
        out.push(d);
    }
    out
}

pub struct Input {
    pub devs: Vec<Dev>,
    held: [bool; NKEYS],
    next_repeat: [u64; NKEYS],
    /// a release waits this long: worn buttons chatter (up-down within a few
    /// ms), which would read as a double press
    release_at: [u64; NKEYS],
    queue: VecDeque<Ev>,
    axis_state: [i8; 6],
    pub host: bool,
    last_scan: u64,
    pub last_activity: u64,
}

const REPEATABLE: [Key; 6] = [Key::Up, Key::Down, Key::Left, Key::Right, Key::L1, Key::R1];
const REPEAT_DELAY: u64 = 300;
const REPEAT_RATE: u64 = 70;

impl Input {
    pub fn new(host: bool) -> Input {
        let devs = if host { Vec::new() } else { open_devices(false) };
        Input {
            devs,
            held: [false; NKEYS],
            next_repeat: [0; NKEYS],
            release_at: [0; NKEYS],
            queue: VecDeque::new(),
            axis_state: [0; 6],
            host,
            last_scan: crate::util::now_ms(),
            last_activity: crate::util::now_ms(),
        }
    }

    /// Exclusive access to the gamepad (EVIOCGRAB): while the in-game menu is
    /// open the paused game must not get the presses queued for it.
    pub fn grab_pad(&self, on: bool) {
        let req = ioc(1, b'E' as u64, 0x90, std::mem::size_of::<libc::c_int>() as u64);
        for d in self.devs.iter().filter(|d| d.kind == DevKind::Pad) {
            unsafe { libc::ioctl(d.f.as_raw_fd(), req as _, on as libc::c_int) };
        }
    }

    pub fn any_held(&self) -> bool {
        self.held.iter().any(|h| *h)
    }

    pub fn has_pad(&self) -> bool {
        self.devs.iter().any(|d| d.kind == DevKind::Pad)
    }

    pub fn fds(&self) -> Vec<libc::pollfd> {
        self.devs.iter().map(|d| libc::pollfd { fd: d.f.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect()
    }

    pub fn held(&self, k: Key) -> bool {
        self.held[k as usize]
    }

    pub fn push(&mut self, k: Key, pressed: bool) {
        self.set(k, pressed);
    }

    fn set(&mut self, k: Key, pressed: bool) {
        let i = k as usize;
        if !self.host && !matches!(k, Key::Power | Key::VolUp | Key::VolDown) {
            if !pressed && self.held[i] {
                if self.release_at[i] == 0 {
                    self.release_at[i] = crate::util::now_ms() + DEBOUNCE;
                }
                return;
            }
            if pressed && self.release_at[i] != 0 {
                // pressed again right after letting go: the contact bounced
                self.release_at[i] = 0;
                return;
            }
        }
        self.release(k, pressed);
    }

    fn release(&mut self, k: Key, pressed: bool) {
        let i = k as usize;
        if self.held[i] == pressed {
            return;
        }
        self.held[i] = pressed;
        self.last_activity = crate::util::now_ms();
        if pressed && REPEATABLE.contains(&k) {
            self.next_repeat[i] = crate::util::now_ms() + REPEAT_DELAY;
        }
        self.queue.push_back(Ev { key: k, pressed, repeat: false });
    }

    fn axis(&mut self, idx: usize, v: i32, info: &AbsInfo, neg: Key, pos: Key, trigger: bool) {
        let (lo, hi) = (info.minimum, info.maximum);
        if hi <= lo {
            return;
        }
        let st = self.axis_state[idx];
        let new = if trigger {
            let t = (v - lo) as f32 / (hi - lo) as f32;
            if t > 0.55 { 1 } else if t < 0.35 { 0 } else { st }
        } else {
            let c = (lo + hi) as f32 / 2.0;
            let t = (v as f32 - c) / ((hi - lo) as f32 / 2.0);
            if t > 0.6 { 1 } else if t < -0.6 { -1 } else if t.abs() < 0.4 { 0 } else { st }
        };
        if new != st {
            self.axis_state[idx] = new;
            if st == -1 { self.set(neg, false) }
            if st == 1 { self.set(pos, false) }
            if new == -1 { self.set(neg, true) }
            if new == 1 { self.set(pos, true) }
        }
    }

    /// Read everything available; then emit due repeats. Returns events.
    pub fn read(&mut self) -> Vec<Ev> {
        let mut gone = false;
        let mut evs: Vec<(DevKind, u16, u16, i32, [AbsInfo; 8])> = Vec::new();
        for d in &mut self.devs {
            let mut buf = [0u8; 24 * 32];
            loop {
                match d.f.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for c in buf[..n].chunks_exact(std::mem::size_of::<InputEvent>()) {
                            let ev: InputEvent = unsafe { std::ptr::read_unaligned(c.as_ptr() as *const InputEvent) };
                            evs.push((d.kind, ev.type_, ev.code, ev.value, d.abs));
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        gone = true;
                        break;
                    }
                }
            }
        }
        for (kind, ty, code, val, abs) in evs {
            match (kind, ty) {
                (DevKind::Pad, EV_KEY) => {
                    let k = match code {
                        0x130 => Some(Key::B), // physical B (bottom)
                        0x131 => Some(Key::A), // physical A (right)
                        0x133 => Some(Key::Y), // physical Y (left)
                        0x134 => Some(Key::X), // physical X (top)
                        0x136 => Some(Key::L1),
                        0x137 => Some(Key::R1),
                        0x138 => Some(Key::L2),
                        0x139 => Some(Key::R2),
                        0x13a => Some(Key::Select),
                        0x13b => Some(Key::Start),
                        0x13c => Some(Key::Menu),
                        0x220 => Some(Key::Up),
                        0x221 => Some(Key::Down),
                        0x222 => Some(Key::Left),
                        0x223 => Some(Key::Right),
                        _ => None,
                    };
                    if let Some(k) = k {
                        if val != 2 {
                            self.set(k, val != 0);
                        }
                    }
                }
                (DevKind::Pad, EV_ABS) => match code {
                    0x10 => {
                        // ABS_HAT0X
                        self.set(Key::Left, val < 0);
                        self.set(Key::Right, val > 0);
                    }
                    0x11 => {
                        self.set(Key::Up, val < 0);
                        self.set(Key::Down, val > 0);
                    }
                    0 => self.axis(0, val, &abs[0], Key::Left, Key::Right, false),
                    1 => self.axis(1, val, &abs[1], Key::Up, Key::Down, false),
                    2 => self.axis(2, val, &abs[2], Key::L2, Key::L2, true),
                    5 => self.axis(5, val, &abs[5], Key::R2, Key::R2, true),
                    _ => {}
                },
                (DevKind::Sys, EV_KEY) => {
                    let k = match code {
                        KEY_POWER => Some(Key::Power),
                        KEY_VOLUMEUP => Some(Key::VolUp),
                        KEY_VOLUMEDOWN => Some(Key::VolDown),
                        _ => None,
                    };
                    if let Some(k) = k {
                        if val == 2 {
                            if matches!(k, Key::VolUp | Key::VolDown) {
                                self.queue.push_back(Ev { key: k, pressed: true, repeat: true });
                            }
                        } else {
                            self.set(k, val != 0);
                        }
                    }
                }
                _ => {}
            }
        }
        let now = crate::util::now_ms();
        for i in 0..NKEYS {
            if self.release_at[i] != 0 && now >= self.release_at[i] {
                self.release_at[i] = 0;
                self.release(KEYS[i], false);
            }
        }
        for k in REPEATABLE {
            let i = k as usize;
            if self.held[i] && self.next_repeat[i] != 0 && now >= self.next_repeat[i] {
                self.next_repeat[i] = now + REPEAT_RATE;
                self.queue.push_back(Ev { key: k, pressed: true, repeat: true });
            }
        }
        if (gone || (!self.has_pad() && !self.host)) && now - self.last_scan > 1000 {
            self.last_scan = now;
            self.devs = open_devices(false);
        }
        self.queue.drain(..).collect()
    }

    /// ms until the next auto-repeat (or None).
    pub fn repeat_timeout(&self) -> Option<u64> {
        let now = crate::util::now_ms();
        let rel = self.release_at.iter().filter(|&&t| t != 0).map(|t| t.saturating_sub(now)).min();
        REPEATABLE
            .iter()
            .filter(|k| self.held[**k as usize] && self.next_repeat[**k as usize] != 0)
            .map(|k| self.next_repeat[*k as usize].saturating_sub(now))
            .chain(rel)
            .min()
    }
}
