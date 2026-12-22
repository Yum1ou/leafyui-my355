//! Miyoo Flip (RK3566) hardware: battery, backlight, audio mixer, CPU governor,
//! suspend, lid, Wi-Fi, UI sounds. Paths verified against NextUI's my355 platform code.
use std::fs;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::util::{paths, read_int, read_string, write_str};

fn host() -> bool {
    paths().host
}

// ------------------------------------------------------------------ battery
pub fn battery() -> (i32, bool) {
    if host() {
        return (76, std::env::var_os("LEAFY_CHARGING").is_some());
    }
    let pct = read_int(Path::new("/sys/class/power_supply/battery/capacity"), 100) as i32;
    let charging = read_int(Path::new("/sys/class/power_supply/ac/online"), 0) == 1
        || read_int(Path::new("/sys/class/power_supply/usb/online"), 0) == 1
        || read_string(Path::new("/sys/class/power_supply/battery/status")).is_some_and(|s| s.trim() == "Charging");
    (pct.clamp(0, 100), charging)
}

// ------------------------------------------------------------------ backlight
const BL: &str = "/sys/class/backlight/backlight";
const BRI_CURVE: [f32; 11] = [0.012, 0.025, 0.04, 0.06, 0.09, 0.14, 0.21, 0.31, 0.46, 0.68, 1.0];

pub fn brightness_level() -> i32 {
    read_int(&paths().tmp.join("bri"), 6).clamp(0, 10) as i32
}

pub fn brightness_set(level: i32) {
    let level = level.clamp(0, 10);
    write_str(&paths().tmp.join("bri"), &level.to_string());
    brightness_apply(level, false);
}

/// Apply a level to the panel. `dim` = temporarily darker (idle).
pub fn brightness_apply(level: i32, dim: bool) {
    if host() {
        return;
    }
    let max = read_int(&Path::new(BL).join("max_brightness"), 255).max(1) as f32;
    let mut f = BRI_CURVE[level.clamp(0, 10) as usize];
    if dim {
        f = (f * 0.3).min(BRI_CURVE[1]);
    }
    let raw = ((f * max).round() as i64).max(1);
    write_str(&Path::new(BL).join("brightness"), &raw.to_string());
}

pub fn backlight_power(on: bool) {
    if host() {
        return;
    }
    write_str(&Path::new(BL).join("bl_power"), if on { "0" } else { "4" });
    if on {
        brightness_apply(brightness_level(), false);
    }
}

// ------------------------------------------------------------------ audio (ALSA control ioctls)
#[repr(C)]
#[derive(Clone, Copy)]
struct ElemId {
    numid: u32,
    iface: i32,
    device: u32,
    subdevice: u32,
    name: [u8; 44],
    index: u32,
}
#[repr(C)]
struct ElemInfo {
    id: ElemId,
    type_: i32,
    access: u32,
    count: u32,
    owner: i32,
    value: [u64; 16],
    reserved: [u8; 64],
}
#[repr(C)]
struct ElemValue {
    id: ElemId,
    indirect: u32,
    _pad: u32,
    value: [i64; 128],
    reserved: [u8; 128],
}
const fn iowr(ty: u8, nr: u8, size: usize) -> u64 {
    (3u64 << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | nr as u64
}
const ELEM_INFO: u64 = iowr(b'U', 0x11, std::mem::size_of::<ElemInfo>());
const ELEM_WRITE: u64 = iowr(b'U', 0x13, std::mem::size_of::<ElemValue>());

pub fn card_index() -> u32 {
    if let Some(s) = read_string(Path::new("/proc/asound/cards")) {
        for line in s.lines() {
            let l = line.trim_start();
            if l.to_lowercase().contains("rk817") {
                if let Some(n) = l.split_whitespace().next().and_then(|n| n.parse().ok()) {
                    return n;
                }
            }
        }
    }
    0
}

struct Mixer {
    f: fs::File,
}
impl Mixer {
    fn open() -> Option<Mixer> {
        Mixer::open_card(card_index())
    }
    fn open_card(n: u32) -> Option<Mixer> {
        let p = format!("/dev/snd/controlC{n}");
        fs::OpenOptions::new().read(true).write(true).open(p).ok().map(|f| Mixer { f })
    }
    /// Integer control set to a percentage of its own range.
    fn set_pct(&self, name: &str, pct: i32) -> bool {
        let Some(info) = self.info(name) else { return false };
        if info.type_ != 2 {
            return false; // SNDRV_CTL_ELEM_TYPE_INTEGER
        }
        let (lo, hi) = (info.value[0] as i64, info.value[1] as i64);
        let v = lo + (hi - lo) * pct.clamp(0, 100) as i64 / 100;
        self.set_int(name, v)
    }
    fn info(&self, name: &str) -> Option<ElemInfo> {
        let mut info: ElemInfo = unsafe { std::mem::zeroed() };
        info.id.iface = 2; // SNDRV_CTL_ELEM_IFACE_MIXER
        let b = name.as_bytes();
        info.id.name[..b.len().min(43)].copy_from_slice(&b[..b.len().min(43)]);
        let r = unsafe { libc::ioctl(self.f.as_raw_fd(), ELEM_INFO as _, &mut info) };
        (r == 0).then_some(info)
    }
    fn set_int(&self, name: &str, v: i64) -> bool {
        let Some(info) = self.info(name) else { return false };
        let mut val: ElemValue = unsafe { std::mem::zeroed() };
        val.id = info.id;
        for i in 0..(info.count as usize).min(128) {
            val.value[i] = v;
        }
        unsafe { libc::ioctl(self.f.as_raw_fd(), ELEM_WRITE as _, &mut val) == 0 }
    }
    fn set_bool(&self, name: &str, on: bool) -> bool {
        self.set_int(name, on as i64)
    }
    fn set_enum(&self, name: &str, item: &str) -> bool {
        let Some(info) = self.info(name) else { return false };
        let items = (info.value[0] & 0xFFFF_FFFF) as u32;
        for i in 0..items {
            let mut q: ElemInfo = unsafe { std::mem::zeroed() };
            q.id = info.id;
            q.value[0] = (i as u64) << 32; // enumerated.item
            if unsafe { libc::ioctl(self.f.as_raw_fd(), ELEM_INFO as _, &mut q) } != 0 {
                continue;
            }
            let bytes: [u8; 128] = unsafe { std::mem::transmute(q.value) };
            let nm = &bytes[8..72];
            let end = nm.iter().position(|&c| c == 0).unwrap_or(64);
            if &nm[..end] == item.as_bytes() {
                let mut val: ElemValue = unsafe { std::mem::zeroed() };
                val.id = info.id;
                val.value[0] = i as i64;
                return unsafe { libc::ioctl(self.f.as_raw_fd(), ELEM_WRITE as _, &mut val) == 0 };
            }
        }
        false
    }
}

fn tinymix(args: &[&str]) {
    let _ = Command::new("tinymix").args(args).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// RK817 DAC attenuation registers (below what "SPK Volume" can reach).
fn rk817_dac(att: u8) {
    const I2C_SLAVE_FORCE: u64 = 0x0706;
    if let Ok(f) = fs::OpenOptions::new().read(true).write(true).open("/dev/i2c-0") {
        let fd = f.as_raw_fd();
        unsafe {
            if libc::ioctl(fd, I2C_SLAVE_FORCE as _, 0x20 as libc::c_ulong) >= 0 {
                for reg in [0x31u8, 0x32u8] {
                    let buf = [reg, att];
                    libc::write(fd, buf.as_ptr() as *const _, 2);
                }
            }
        }
    }
}

/// Volume of another card (a USB DAC), by the first control name it has.
pub fn card_volume(card: u32, names: &[&str], pct: i32) {
    if let Some(m) = Mixer::open_card(card) {
        for n in names {
            if m.set_pct(n, pct) {
                m.set_bool(&n.replace("Volume", "Switch"), pct > 0);
                return;
            }
        }
    }
}

pub fn jack() -> bool {
    !host() && read_int(Path::new("/sys/class/gpio/gpio150/value"), 1) == 0
}

/// Where the sound goes now; each output keeps its own volume.
pub const OUTPUTS: [&str; 3] = ["spk", "hp", "usb"];

pub fn output_now() -> &'static str {
    if crate::audio::cards().iter().any(|c| c.usb) {
        "usb"
    } else if jack() {
        "hp"
    } else {
        "spk"
    }
}

pub fn volume_of(out: &str) -> i32 {
    // headphones start quieter than the speaker, a DAC at the speaker's level
    let def = match out {
        "hp" => 6,
        _ => read_int(&paths().tmp.join("vol"), 10) as i32,
    };
    read_int(&paths().tmp.join(format!("vol_{out}")), def as i64).clamp(0, 20) as i32
}

pub fn volume_set_of(out: &str, level: i32) {
    write_str(&paths().tmp.join(format!("vol_{out}")), &level.clamp(0, 20).to_string());
}

pub fn volume_level() -> i32 {
    volume_of(output_now())
}

pub fn volume_set(level: i32) {
    let level = level.clamp(0, 20);
    let out = output_now();
    volume_set_of(out, level);
    write_str(&paths().tmp.join("vol"), &level.to_string());
    volume_apply(level);
}

pub fn volume_apply(level: i32) {
    if host() {
        return;
    }
    // a USB DAC has its own volume; the built-in codec keeps the level of its own output
    let usb_cards: Vec<_> = crate::audio::cards().into_iter().filter(|c| c.usb).collect();
    let level = if usb_cards.is_empty() {
        level
    } else {
        for c in &usb_cards {
            crate::audio::usb_volume(c, level.clamp(0, 20) * 5);
        }
        volume_of(if jack() { "hp" } else { "spk" })
    };
    let val = level.clamp(0, 20) as i64 * 5; // 0..100
    let path = if val == 0 { "OFF" } else if jack() { "HP" } else { "SPK" };
    let att = ((100 - val) * 8) / 5;
    let spk = 100 - att.min(100);
    let ok = match Mixer::open() {
        Some(m) => {
            let a = m.set_enum("Playback Path", path);
            m.set_bool("Speaker Switch", path == "SPK");
            m.set_bool("Headphone Switch", path == "HP");
            let b = m.set_int("SPK Volume", spk);
            a && b
        }
        None => false,
    };
    if !ok {
        tinymix(&["set", "Playback Path", path]);
        tinymix(&["set", "SPK Volume", &spk.to_string()]);
    }
    rk817_dac(att.clamp(0, 255) as u8);
}

pub fn mute(on: bool) {
    if host() {
        return;
    }
    if on {
        if let Some(m) = Mixer::open() {
            if m.set_enum("Playback Path", "OFF") {
                return;
            }
        }
        tinymix(&["set", "Playback Path", "OFF"]);
    } else {
        volume_apply(volume_level());
    }
}

// ------------------------------------------------------------------ UI sounds
/// The music player holds the sound device (and keeps the console awake).
pub fn music_active() -> bool {
    paths().tmp.join("music").exists()
}

static LAST_SOUND: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SOUNDS: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<Snd>>> = std::sync::OnceLock::new();
/// Set while the sound thread holds the device.
static SOUND_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

enum Snd {
    Play(std::sync::Arc<Vec<i16>>),
    Release,
}

/// 48 kHz stereo 16-bit samples of a WAV file (the data chunk).
fn load_wav(p: &Path) -> Option<Vec<i16>> {
    let b = fs::read(p).ok()?;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let (mut i, mut ch, mut bits) = (12, 2u16, 16u16);
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let n = u32::from_le_bytes(b[i + 4..i + 8].try_into().ok()?) as usize;
        let body = &b[i + 8..(i + 8 + n).min(b.len())];
        if id == b"fmt " && body.len() >= 16 {
            ch = u16::from_le_bytes([body[2], body[3]]);
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            if bits != 16 {
                return None;
            }
            let v: Vec<i16> = body.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
            return Some(if ch == 1 { v.iter().flat_map(|&x| [x, x]).collect() } else { v });
        }
        i += 8 + n + (n & 1);
    }
    None
}

/// The sound thread: one device open while sounds play (5 ms periods, so a sound
/// starts at once and sounds can overlap), closed right after so a game or the
/// music player can have it.
fn sound_thread(rx: std::sync::mpsc::Receiver<Snd>) {
    use std::sync::mpsc::RecvTimeoutError;
    let mut pcm: Option<crate::audio::Pcm> = None;
    let mut voices: Vec<(std::sync::Arc<Vec<i16>>, usize)> = Vec::new();
    let mut buf = vec![0i16; 512];
    let mut bytes = Vec::with_capacity(1024);
    loop {
        let msg = if voices.is_empty() {
            if pcm.is_some() {
                // let the tail play out, then give the device back
                match rx.recv_timeout(std::time::Duration::from_millis(120)) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => {
                        if let Some(p) = pcm.as_mut() {
                            p.drain();
                        }
                        pcm = None;
                        SOUND_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
                        continue;
                    }
                    Err(_) => return,
                }
            } else {
                match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return,
                }
            }
        } else {
            rx.try_recv().ok()
        };
        match msg {
            Some(Snd::Play(s)) => {
                if pcm.is_none() {
                    let card = crate::audio::output_card(crate::theme::settings().m_usb);
                    let Some(card) = card else { continue };
                    SOUND_OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
                    match crate::audio::Pcm::open_with(&card, 48000, 2, crate::audio::Fmt::S16, 256) {
                        Ok(p) => pcm = Some(p),
                        Err(_) => {
                            SOUND_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
                            continue;
                        }
                    }
                }
                voices.truncate(3);
                voices.push((s, 0));
            }
            Some(Snd::Release) => {
                voices.clear();
                pcm = None;
                SOUND_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
                continue;
            }
            None => {}
        }
        let Some(p) = pcm.as_mut() else {
            voices.clear();
            continue;
        };
        if voices.is_empty() {
            continue;
        }
        buf.iter_mut().for_each(|x| *x = 0);
        for (v, pos) in voices.iter_mut() {
            let n = (v.len() - *pos).min(buf.len());
            for (o, &x) in buf.iter_mut().zip(&v[*pos..*pos + n]) {
                *o = o.saturating_add(x);
            }
            *pos += n;
        }
        voices.retain(|(v, pos)| *pos < v.len());
        bytes.clear();
        buf.iter().for_each(|v| bytes.extend_from_slice(&v.to_le_bytes()));
        if p.write(&bytes).is_err() {
            pcm = None;
            voices.clear();
            SOUND_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

fn sound_cache(name: &str) -> Option<std::sync::Arc<Vec<i16>>> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Arc<Vec<i16>>>>>> = OnceLock::new();
    let mut c = CACHE.get_or_init(Default::default).lock().ok()?;
    c.entry(name.to_string()).or_insert_with(|| load_wav(&paths().res.join("sounds").join(format!("{name}.wav"))).map(Arc::new)).clone()
}

/// The music player wants the device: stop UI sounds now.
pub fn sounds_release() {
    if !SOUND_OPEN.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if let Some(tx) = SOUNDS.get() {
        let _ = tx.lock().unwrap().send(Snd::Release);
    }
    for _ in 0..40 {
        if !SOUND_OPEN.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

pub fn play(name: &str) {
    if host() || !crate::theme::settings().sounds || volume_level() == 0 || music_active() {
        return;
    }
    let now = crate::util::now_ms();
    if now.saturating_sub(LAST_SOUND.load(std::sync::atomic::Ordering::Relaxed)) < 45 {
        return;
    }
    LAST_SOUND.store(now, std::sync::atomic::Ordering::Relaxed);
    let Some(snd) = sound_cache(name) else { return };
    let tx = SOUNDS.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || sound_thread(rx));
        std::sync::Mutex::new(tx)
    });
    let _ = tx.lock().unwrap().send(Snd::Play(snd));
}

// ------------------------------------------------------------------ CPU
pub fn cpu_profile(profile: &str) {
    if host() {
        return;
    }
    let pol = Path::new("/sys/devices/system/cpu/cpufreq/policy0");
    let mut freqs: Vec<u64> = read_string(&pol.join("scaling_available_frequencies"))
        .map(|s| s.split_whitespace().filter_map(|x| x.parse().ok()).collect())
        .unwrap_or_default();
    freqs.sort();
    if freqs.is_empty() {
        return;
    }
    let lo = freqs[0];
    let second_max = freqs[freqs.len().saturating_sub(2).min(freqs.len() - 1)];
    let near = |target: u64| *freqs.iter().min_by_key(|f| (**f as i64 - target as i64).abs()).unwrap();
    let (gov, min, max) = match profile {
        "ui" => ("schedutil", lo, near(1_416_000)),
        "save" => ("schedutil", lo, near(1_104_000)),
        "perf" => ("performance", second_max, second_max),
        _ => ("schedutil", lo, second_max),
    };
    let avail = read_string(&pol.join("scaling_available_governors")).unwrap_or_default();
    let gov = if avail.contains(gov) { gov } else if avail.contains("ondemand") { "ondemand" } else { "performance" };
    write_str(&pol.join("scaling_min_freq"), &lo.to_string());
    write_str(&pol.join("scaling_governor"), gov);
    write_str(&pol.join("scaling_max_freq"), &max.to_string());
    write_str(&pol.join("scaling_min_freq"), &min.to_string());
}

// ------------------------------------------------------------------ misc
pub fn lid_open() -> bool {
    host() || read_int(Path::new("/sys/devices/platform/hall-mh248/hallvalue"), 1) != 0
}

pub fn wifi(on: bool) {
    if host() {
        return;
    }
    let s = paths().sys.join("bin/wifi.sh");
    let _ = Command::new("sh").arg(s).arg(if on { "on" } else { "off" }).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

/// Suspend to RAM. Blocks until resumed. Retries on EBUSY.
pub fn suspend_to_ram() -> bool {
    if host() {
        return true;
    }
    for _ in 0..5 {
        if fs::write("/sys/power/state", "mem").is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    false
}

pub fn sd_free_bytes() -> u64 {
    let p = std::ffi::CString::new(paths().root.to_string_lossy().as_bytes()).unwrap();
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(p.as_ptr(), &mut st) == 0 {
            return st.f_bavail as u64 * st.f_frsize as u64;
        }
    }
    0
}

pub fn sd_total_bytes() -> u64 {
    let p = std::ffi::CString::new(paths().root.to_string_lossy().as_bytes()).unwrap();
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(p.as_ptr(), &mut st) == 0 {
            return st.f_blocks as u64 * st.f_frsize as u64;
        }
    }
    0
}

pub fn firmware_version() -> String {
    read_string(Path::new("/usr/miyoo/version")).map(|s| s.trim().to_string()).unwrap_or_else(|| "—".into())
}

// ------------------------------------------------------------------ kernel uevents
/// Netlink socket with kernel uevents: battery / charger changes arrive as events,
/// so nothing has to poll the battery on a timer.
pub fn uevent_socket() -> Option<i32> {
    unsafe {
        let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC, libc::NETLINK_KOBJECT_UEVENT);
        if fd < 0 {
            return None;
        }
        let mut sa: libc::sockaddr_nl = std::mem::zeroed();
        sa.nl_family = libc::AF_NETLINK as u16;
        sa.nl_groups = 1;
        if libc::bind(fd, &sa as *const _ as *const libc::sockaddr, std::mem::size_of::<libc::sockaddr_nl>() as u32) != 0 {
            libc::close(fd);
            return None;
        }
        Some(fd)
    }
}

/// Drain the socket; true if any event concerned power supplies.
pub fn uevent_power(fd: i32) -> bool {
    let mut buf = [0u8; 4096];
    let mut hit = false;
    loop {
        let n = unsafe { libc::recv(fd, buf.as_mut_ptr() as *mut _, buf.len(), 0) };
        if n <= 0 {
            break;
        }
        if buf[..n as usize].windows(12).any(|w| w == b"power_supply") {
            hit = true;
        }
    }
    hit
}
