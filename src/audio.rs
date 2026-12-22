//! Sound for the music player: PCM written straight to the ALSA kernel device
//! with ioctls (the static binary has no libasound), the choice of output (the
//! built-in codec or a USB DAC), the DSP (EQ, stereo width, dither) and the FFT
//! behind the visualizer.
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;

// ------------------------------------------------------------------ outputs
/// A sound card that can play.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub index: u32,
    pub usb: bool,
    pub name: String,
}

/// Cards from /proc/asound/cards; a USB DAC first when one is plugged in.
pub fn cards() -> Vec<Card> {
    let Ok(s) = std::fs::read_to_string("/proc/asound/cards") else { return Vec::new() };
    let mut v = Vec::new();
    for line in s.lines() {
        // " 1 [TINY           ]: USB-Audio - SnowSky TINY"
        let l = line.trim_start();
        let Some((num, rest)) = l.split_once(' ') else { continue };
        let Ok(index) = num.parse::<u32>() else { continue };
        let Some((_, desc)) = rest.split_once("]: ") else { continue };
        let (driver, name) = desc.split_once(" - ").unwrap_or((desc, desc));
        if !std::path::Path::new(&format!("/dev/snd/pcmC{index}D0p")).exists() {
            continue;
        }
        v.push(Card { index, usb: driver.trim() == "USB-Audio", name: name.trim().to_string() });
    }
    v.sort_by_key(|c| !c.usb);
    v
}

/// Where the music goes: a USB DAC when allowed and present, else the built-in codec.
pub fn output_card(allow_usb: bool) -> Option<Card> {
    let all = cards();
    if allow_usb {
        if let Some(c) = all.iter().find(|c| c.usb) {
            return Some(c.clone());
        }
    }
    let internal = crate::hw::card_index();
    all.into_iter().find(|c| c.index == internal).or_else(|| Some(Card { index: internal, usb: false, name: "RK817".into() }))
}

// ------------------------------------------------------------------ ALSA PCM
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fmt {
    S16,
    /// 24-bit in three bytes (what many USB DACs take)
    S24_3,
    S32,
}

impl Fmt {
    pub fn bytes(self) -> usize {
        match self {
            Fmt::S16 => 2,
            Fmt::S24_3 => 3,
            Fmt::S32 => 4,
        }
    }
    /// Bits of real resolution.
    pub fn depth(self) -> u32 {
        match self {
            Fmt::S16 => 16,
            Fmt::S24_3 => 24,
            Fmt::S32 => 32,
        }
    }
    fn alsa(self) -> u32 {
        match self {
            Fmt::S16 => 2,    // SNDRV_PCM_FORMAT_S16_LE
            Fmt::S24_3 => 32, // SNDRV_PCM_FORMAT_S24_3LE
            Fmt::S32 => 10,   // SNDRV_PCM_FORMAT_S32_LE
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Mask {
    bits: [u32; 8],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Interval {
    min: u32,
    max: u32,
    flags: u32, // openmin:1 openmax:1 integer:1 empty:1
}
/// struct snd_pcm_hw_params
#[repr(C)]
struct HwParams {
    flags: u32,
    masks: [Mask; 3],
    mres: [Mask; 5],
    intervals: [Interval; 12],
    ires: [Interval; 9],
    rmask: u32,
    cmask: u32,
    info: u32,
    msbits: u32,
    rate_num: u32,
    rate_den: u32,
    fifo_size: libc::c_ulong,
    reserved: [u8; 64],
}
#[repr(C)]
struct XferI {
    result: libc::c_long,
    buf: *const libc::c_void,
    frames: libc::c_ulong,
}

const fn ioc(dir: u64, nr: u64, size: usize) -> u64 {
    (dir << 30) | ((size as u64) << 16) | (0x41 << 8) | nr
}
const HW_REFINE: u64 = ioc(3, 0x10, std::mem::size_of::<HwParams>());
const HW_PARAMS: u64 = ioc(3, 0x11, std::mem::size_of::<HwParams>());
const PREPARE: u64 = ioc(0, 0x40, 0);
const DROP: u64 = ioc(0, 0x43, 0);
const DRAIN: u64 = ioc(0, 0x44, 0);
const PAUSE: u64 = ioc(1, 0x45, std::mem::size_of::<libc::c_int>());
const RESUME: u64 = ioc(0, 0x47, 0);
const DELAY: u64 = ioc(2, 0x21, std::mem::size_of::<libc::c_long>());
const WRITEI: u64 = ioc(1, 0x50, std::mem::size_of::<XferI>());

const P_ACCESS: usize = 0;
const P_FORMAT: usize = 1;
const P_SUBFORMAT: usize = 2;
const P_SAMPLE_BITS: usize = 8;
const P_FRAME_BITS: usize = 9;
const P_CHANNELS: usize = 10;
const P_RATE: usize = 11;
const P_PERIOD_SIZE: usize = 13;
const P_PERIODS: usize = 15;
const P_BUFFER_SIZE: usize = 17;

impl HwParams {
    fn any() -> Box<HwParams> {
        let mut p: Box<HwParams> = Box::new(unsafe { std::mem::zeroed() });
        for m in p.masks.iter_mut().chain(p.mres.iter_mut()) {
            m.bits = [!0; 8];
        }
        for i in p.intervals.iter_mut().chain(p.ires.iter_mut()) {
            *i = Interval { min: 0, max: !0, flags: 0 };
        }
        p.rmask = !0;
        p.info = !0;
        p
    }
    fn mask(&mut self, param: usize, bit: u32) {
        let m = &mut self.masks[param];
        m.bits = [0; 8];
        m.bits[(bit >> 5) as usize] |= 1 << (bit & 31);
    }
    fn has(&self, param: usize, bit: u32) -> bool {
        self.masks[param].bits[(bit >> 5) as usize] & (1 << (bit & 31)) != 0
    }
    fn set(&mut self, param: usize, v: u32) {
        self.intervals[param - 8] = Interval { min: v, max: v, flags: 1 << 2 };
    }
    fn get(&self, param: usize) -> u32 {
        self.intervals[param - 8].min
    }
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

pub struct Pcm {
    f: File,
    pub card: Card,
    pub rate: u32,
    pub channels: u32,
    pub fmt: Fmt,
    pub buffer: u32,
    paused_by_drop: bool,
}

fn open_dev(card: &Card) -> Result<File, String> {
    let path = format!("/dev/snd/pcmC{}D0p", card.index);
    OpenOptions::new().read(true).write(true).custom_flags(libc::O_CLOEXEC).open(&path).map_err(|e| format!("{path}: {e}"))
}

/// What the card accepts: formats (best first) and the rate range.
pub fn caps(card: &Card) -> Option<(Vec<Fmt>, u32, u32)> {
    let f = open_dev(card).ok()?;
    let mut p = HwParams::any();
    p.mask(P_ACCESS, 3);
    if unsafe { libc::ioctl(f.as_raw_fd(), HW_REFINE as _, &mut *p) } != 0 {
        return None;
    }
    let fmts = [Fmt::S32, Fmt::S24_3, Fmt::S16].into_iter().filter(|f| p.has(P_FORMAT, f.alsa())).collect();
    let r = p.intervals[P_RATE - 8];
    Some((fmts, r.min, r.max))
}

impl Pcm {
    /// Open the card at exactly this rate/format: no resampling anywhere.
    pub fn open(card: &Card, rate: u32, channels: u32, fmt: Fmt) -> Result<Pcm, String> {
        // ~185 ms buffer in four periods: few wake-ups, still quick to pause and seek
        Pcm::open_with(card, rate, channels, fmt, (rate / 1000 * 46).next_power_of_two().clamp(256, 16384))
    }

    /// Like `open`, with a chosen period (frames); four periods are buffered.
    pub fn open_with(card: &Card, rate: u32, channels: u32, fmt: Fmt, period: u32) -> Result<Pcm, String> {
        let f = open_dev(card)?;
        let mut last = 0;
        for tight in [true, false] {
            let mut p = HwParams::any();
            p.flags = 1; // SNDRV_PCM_HW_PARAMS_NORESAMPLE
            p.mask(P_ACCESS, 3); // RW_INTERLEAVED
            p.mask(P_FORMAT, fmt.alsa());
            p.mask(P_SUBFORMAT, 0);
            p.set(P_SAMPLE_BITS, fmt.bytes() as u32 * 8);
            p.set(P_FRAME_BITS, fmt.bytes() as u32 * 8 * channels);
            p.set(P_CHANNELS, channels);
            p.set(P_RATE, rate);
            if tight {
                p.set(P_PERIOD_SIZE, period);
                p.set(P_PERIODS, 4);
            }
            if unsafe { libc::ioctl(f.as_raw_fd(), HW_PARAMS as _, &mut *p) } == 0 {
                let buffer = p.get(P_BUFFER_SIZE);
                if unsafe { libc::ioctl(f.as_raw_fd(), PREPARE as _) } != 0 {
                    return Err(format!("prepare: errno {}", errno()));
                }
                return Ok(Pcm { f, card: card.clone(), rate, channels, fmt, buffer, paused_by_drop: false });
            }
            last = errno();
        }
        Err(format!("{} Hz {:?} x{channels}: errno {last}", rate, fmt))
    }

    /// Write whole frames; blocks while the buffer is full. Recovers from underruns and suspend.
    pub fn write(&mut self, data: &[u8]) -> Result<(), String> {
        let fb = self.fmt.bytes() * self.channels as usize;
        let mut off = 0;
        let mut tries = 0;
        while off + fb <= data.len() {
            let mut x = XferI { result: 0, buf: data[off..].as_ptr() as *const _, frames: ((data.len() - off) / fb) as _ };
            if unsafe { libc::ioctl(self.f.as_raw_fd(), WRITEI as _, &mut x) } < 0 {
                tries += 1;
                if tries > 50 {
                    return Err("write keeps failing".into());
                }
                match errno() {
                    libc::EINTR | libc::EAGAIN => {}
                    libc::EPIPE | libc::EBADFD => unsafe {
                        libc::ioctl(self.f.as_raw_fd(), PREPARE as _);
                    },
                    libc::ESTRPIPE => {
                        for _ in 0..20 {
                            if unsafe { libc::ioctl(self.f.as_raw_fd(), RESUME as _) } == 0 || errno() != libc::EAGAIN {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(50));
                        }
                        unsafe { libc::ioctl(self.f.as_raw_fd(), PREPARE as _) };
                    }
                    e => return Err(format!("write: errno {e}")), // ENODEV: the DAC was unplugged
                }
                continue;
            }
            off += x.result as usize * fb;
        }
        Ok(())
    }

    /// Frames written but not heard yet.
    pub fn delay(&self) -> u32 {
        let mut d: libc::c_long = 0;
        if unsafe { libc::ioctl(self.f.as_raw_fd(), DELAY as _, &mut d) } == 0 {
            d.max(0) as u32
        } else {
            0
        }
    }

    pub fn pause(&mut self, on: bool) {
        let fd = self.f.as_raw_fd();
        if on {
            if unsafe { libc::ioctl(fd, PAUSE as _, 1 as libc::c_int) } != 0 {
                unsafe { libc::ioctl(fd, DROP as _) };
                self.paused_by_drop = true;
            }
        } else if self.paused_by_drop {
            unsafe { libc::ioctl(fd, PREPARE as _) };
            self.paused_by_drop = false;
        } else if unsafe { libc::ioctl(fd, PAUSE as _, 0 as libc::c_int) } != 0 {
            unsafe { libc::ioctl(fd, PREPARE as _) };
        }
    }

    /// Throw away what's buffered (seek, skip).
    pub fn flush(&mut self) {
        let fd = self.f.as_raw_fd();
        unsafe {
            libc::ioctl(fd, DROP as _);
            libc::ioctl(fd, PREPARE as _);
        }
        self.paused_by_drop = false;
    }

    /// Let the buffer play out (end of the queue, before switching formats).
    pub fn drain(&mut self) {
        unsafe { libc::ioctl(self.f.as_raw_fd(), DRAIN as _) };
    }
}

// ------------------------------------------------------------------ DSP
pub const EQ_FREQS: [f32; 5] = [60.0, 230.0, 910.0, 3600.0, 14000.0];

/// Presets (dB per band); "custom" keeps the user's own bands.
pub const EQ_PRESETS: &[(&str, [f32; 5])] = &[
    ("flat", [0.0, 0.0, 0.0, 0.0, 0.0]),
    ("bass", [6.0, 3.5, 0.0, 0.0, 0.5]),
    ("warm", [3.0, 2.0, 0.0, -1.5, -2.5]),
    ("vocal", [-2.0, -1.0, 3.0, 3.5, 1.0]),
    ("bright", [-1.0, 0.0, 0.5, 3.0, 5.0]),
    ("loud", [5.0, 2.0, -1.5, 2.0, 4.5]),
    ("custom", [0.0; 5]),
];

#[derive(Clone, Debug, PartialEq)]
pub struct DspCfg {
    pub eq: [f32; 5],
    /// 1.0 = as recorded, 0 = mono, 2 = twice as wide
    pub width: f32,
    pub bitperfect: bool,
}

impl DspCfg {
    /// Nothing to do: samples go to the DAC untouched.
    pub fn neutral(&self) -> bool {
        self.bitperfect || (self.eq.iter().all(|g| g.abs() < 0.05) && (self.width - 1.0).abs() < 0.01)
    }
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z: [[f64; 4]; 2], // per channel: x1 x2 y1 y2
}

impl Biquad {
    /// RBJ cookbook: peaking, or shelves for the outer bands.
    fn new(kind: i32, fs: f64, f0: f64, db: f64) -> Biquad {
        let a = 10f64.powf(db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * (f0 / fs).min(0.49);
        let (s, c) = w0.sin_cos();
        let (b0, b1, b2, a0, a1, a2);
        if kind == 0 {
            let alpha = s / (2.0 * 1.1);
            b0 = 1.0 + alpha * a;
            b1 = -2.0 * c;
            b2 = 1.0 - alpha * a;
            a0 = 1.0 + alpha / a;
            a1 = -2.0 * c;
            a2 = 1.0 - alpha / a;
        } else {
            let alpha = s / 2.0 * std::f64::consts::SQRT_2;
            let sq = 2.0 * a.sqrt() * alpha;
            if kind < 0 {
                b0 = a * ((a + 1.0) - (a - 1.0) * c + sq);
                b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * c);
                b2 = a * ((a + 1.0) - (a - 1.0) * c - sq);
                a0 = (a + 1.0) + (a - 1.0) * c + sq;
                a1 = -2.0 * ((a - 1.0) + (a + 1.0) * c);
                a2 = (a + 1.0) + (a - 1.0) * c - sq;
            } else {
                b0 = a * ((a + 1.0) + (a - 1.0) * c + sq);
                b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * c);
                b2 = a * ((a + 1.0) + (a - 1.0) * c - sq);
                a0 = (a + 1.0) - (a - 1.0) * c + sq;
                a1 = 2.0 * ((a - 1.0) - (a + 1.0) * c);
                a2 = (a + 1.0) - (a - 1.0) * c - sq;
            }
        }
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, z: [[0.0; 4]; 2] }
    }
    #[inline]
    fn run(&mut self, ch: usize, x: f64) -> f64 {
        let z = &mut self.z[ch];
        let y = self.b0 * x + self.b1 * z[0] + self.b2 * z[1] - self.a1 * z[2] - self.a2 * z[3];
        z[1] = z[0];
        z[0] = x;
        z[3] = z[2];
        z[2] = y;
        y
    }
}

pub struct Dsp {
    pub cfg: DspCfg,
    rate: u32,
    bands: Vec<Biquad>,
    pre: f32,
    rng: u32,
}

impl Dsp {
    pub fn new(cfg: DspCfg, rate: u32) -> Dsp {
        let mut d = Dsp { cfg: cfg.clone(), rate, bands: Vec::new(), pre: 1.0, rng: 0x1234_5678 };
        d.rebuild();
        d
    }
    pub fn set(&mut self, cfg: DspCfg, rate: u32) {
        if cfg != self.cfg || rate != self.rate {
            self.cfg = cfg;
            self.rate = rate;
            self.rebuild();
        }
    }
    fn rebuild(&mut self) {
        let fs = self.rate.max(8000) as f64;
        self.bands = EQ_FREQS
            .iter()
            .zip(self.cfg.eq)
            .enumerate()
            .filter(|(_, (_, g))| g.abs() >= 0.05)
            .map(|(i, (&f, g))| Biquad::new(if i == 0 { -1 } else if i == EQ_FREQS.len() - 1 { 1 } else { 0 }, fs, f as f64, g as f64))
            .collect();
        // headroom for boosts so the limiter rarely has to work
        let boost = self.cfg.eq.iter().cloned().fold(0.0f32, f32::max);
        let wide = (self.cfg.width - 1.0).max(0.0) * 3.0;
        self.pre = 10f32.powf(-(boost * 0.8 + wide) / 20.0);
    }

    /// Interleaved f32 in place.
    pub fn process(&mut self, buf: &mut [f32], ch: usize) {
        if !self.bands.is_empty() {
            for (i, x) in buf.iter_mut().enumerate() {
                let c = (i % ch).min(1);
                let mut v = *x as f64;
                for b in self.bands.iter_mut() {
                    v = b.run(c, v);
                }
                *x = v as f32;
            }
        }
        if ch == 2 && (self.cfg.width - 1.0).abs() >= 0.01 {
            let w = self.cfg.width;
            for f in buf.chunks_exact_mut(2) {
                let m = (f[0] + f[1]) * 0.5;
                let s = (f[0] - f[1]) * 0.5 * w;
                f[0] = m + s;
                f[1] = m - s;
            }
        }
        let pre = self.pre;
        for x in buf.iter_mut() {
            let v = *x * pre;
            // soft knee above -1 dBFS instead of hard clipping
            let a = v.abs();
            *x = if a <= 0.89 { v } else { v.signum() * (0.89 + 0.11 * ((a - 0.89) / 0.11).tanh()) };
        }
    }

    /// f32 -> 16-bit with TPDF dither (only used when the DSP changed the samples).
    pub fn to_s16(&mut self, buf: &[f32], out: &mut Vec<u8>) {
        out.clear();
        out.reserve(buf.len() * 2);
        for &x in buf {
            let d = (self.rand() - self.rand()) * 0.5;
            let v = (x * 32767.0 + d).round().clamp(-32768.0, 32767.0) as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// Pack i32 samples (full scale) for the device.
pub fn pack_i32(buf: &[i32], fmt: Fmt, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(buf.len() * fmt.bytes());
    match fmt {
        Fmt::S32 => buf.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes())),
        Fmt::S24_3 => buf.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()[1..4])),
        Fmt::S16 => buf.iter().for_each(|v| out.extend_from_slice(&((v >> 16) as i16).to_le_bytes())),
    }
}

pub fn f32_to_i32(buf: &[f32], out: &mut Vec<i32>) {
    out.clear();
    out.extend(buf.iter().map(|&x| (x as f64 * 2147483647.0).round().clamp(-2147483648.0, 2147483647.0) as i32));
}

// ------------------------------------------------------------------ FFT
/// Magnitudes in `bands` log-spaced bands (0..1, about -60..0 dB) of a Hann-windowed block.
pub fn spectrum(samples: &[f32], rate: u32, bands: usize) -> Vec<f32> {
    let n = samples.len().next_power_of_two().min(4096).max(64);
    let mut re: Vec<f32> = (0..n)
        .map(|i| {
            let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (n - 1) as f32).cos();
            samples.get(i).copied().unwrap_or(0.0) * w
        })
        .collect();
    let mut im = vec![0.0f32; n];
    fft(&mut re, &mut im);
    let bin_hz = rate as f32 / n as f32;
    let (lo, hi) = (45.0f32, (rate as f32 / 2.0).min(16000.0));
    (0..bands)
        .map(|b| {
            let f0 = lo * (hi / lo).powf(b as f32 / bands as f32);
            let f1 = lo * (hi / lo).powf((b + 1) as f32 / bands as f32);
            let (i0, i1) = (((f0 / bin_hz) as usize).max(1), ((f1 / bin_hz).ceil() as usize).min(n / 2));
            let mut m = 0.0f32;
            for i in i0..i1.max(i0 + 1) {
                m = m.max((re[i] * re[i] + im[i] * im[i]).sqrt());
            }
            let db = 20.0 * (m / (n as f32 / 4.0)).max(1e-6).log10();
            ((db + 60.0) / 60.0).clamp(0.0, 1.0)
        })
        .collect()
}

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f32::consts::PI / len as f32;
        let (ws, wc) = ang.sin_cos();
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wc - ci * ws;
                ci = cr * ws + ci * wc;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

// ------------------------------------------------------------------ USB DAC volume
/// Set a USB DAC's own volume (its mixer, not the built-in codec's), 0..100.
pub fn usb_volume(card: &Card, pct: i32) {
    crate::hw::card_volume(card.index, &["PCM Playback Volume", "Master Playback Volume", "Headphone Playback Volume", "Speaker Playback Volume"], pct);
}
