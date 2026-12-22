//! Sound: two square channels (the first with a frequency sweep), a wave
//! channel and noise, the 512 Hz frame sequencer (length, envelope, sweep),
//! stereo panning, mixed down to 48 kHz stereo samples.

pub const RATE: u32 = 48_000;
const CLOCK: u32 = 4_194_304;
const DUTY: [[u8; 8]; 4] = [[0, 0, 0, 0, 0, 0, 0, 1], [1, 0, 0, 0, 0, 0, 0, 1], [1, 0, 0, 0, 0, 1, 1, 1], [0, 1, 1, 1, 1, 1, 1, 0]];

#[derive(Default, Clone)]
struct Square {
    on: bool,
    dac: bool,
    duty: u8,
    pos: u8,
    timer: i32,
    freq: u16,
    len: u16,
    len_on: bool,
    vol: u8,
    env_init: u8,
    env_up: bool,
    env_period: u8,
    env_timer: u8,
    // sweep (channel 1)
    sw_period: u8,
    sw_down: bool,
    sw_shift: u8,
    sw_timer: u8,
    sw_on: bool,
    sw_shadow: u16,
}

impl Square {
    fn period(&self) -> i32 {
        (2048 - self.freq as i32) * 4
    }
    fn clock(&mut self, n: i32) {
        self.timer -= n;
        while self.timer <= 0 {
            self.timer += self.period();
            self.pos = (self.pos + 1) & 7;
        }
    }
    fn out(&self) -> u8 {
        if self.on && self.dac {
            DUTY[self.duty as usize][self.pos as usize] * self.vol
        } else {
            0
        }
    }
    fn length(&mut self) {
        if self.len_on && self.len > 0 {
            self.len -= 1;
            if self.len == 0 {
                self.on = false;
            }
        }
    }
    fn envelope(&mut self) {
        if self.env_period == 0 {
            return;
        }
        if self.env_timer > 0 {
            self.env_timer -= 1;
        }
        if self.env_timer == 0 {
            self.env_timer = self.env_period;
            if self.env_up && self.vol < 15 {
                self.vol += 1;
            } else if !self.env_up && self.vol > 0 {
                self.vol -= 1;
            }
        }
    }
    fn sweep_calc(&mut self) -> u16 {
        let d = self.sw_shadow >> self.sw_shift;
        let f = if self.sw_down { self.sw_shadow.wrapping_sub(d) } else { self.sw_shadow + d };
        if f > 2047 {
            self.on = false;
        }
        f
    }
    fn sweep(&mut self) {
        if self.sw_timer > 0 {
            self.sw_timer -= 1;
        }
        if self.sw_timer == 0 {
            self.sw_timer = if self.sw_period == 0 { 8 } else { self.sw_period };
            if self.sw_on && self.sw_period > 0 {
                let f = self.sweep_calc();
                if f <= 2047 && self.sw_shift > 0 {
                    self.sw_shadow = f;
                    self.freq = f;
                    self.sweep_calc();
                }
            }
        }
    }
    fn trigger(&mut self) {
        self.on = self.dac;
        if self.len == 0 {
            self.len = 64;
        }
        self.timer = self.period();
        self.vol = self.env_init;
        self.env_timer = self.env_period;
        self.sw_shadow = self.freq;
        self.sw_timer = if self.sw_period == 0 { 8 } else { self.sw_period };
        self.sw_on = self.sw_period > 0 || self.sw_shift > 0;
        if self.sw_shift > 0 {
            self.sweep_calc();
        }
    }
}

#[derive(Default, Clone)]
struct Wave {
    on: bool,
    dac: bool,
    freq: u16,
    timer: i32,
    pos: u8,
    len: u16,
    len_on: bool,
    shift: u8,
    ram: [u8; 16],
}

impl Wave {
    fn clock(&mut self, n: i32) {
        self.timer -= n;
        while self.timer <= 0 {
            self.timer += (2048 - self.freq as i32) * 2;
            self.pos = (self.pos + 1) & 31;
        }
    }
    fn out(&self) -> u8 {
        if !self.on || !self.dac || self.shift == 0 {
            return 0;
        }
        let b = self.ram[(self.pos / 2) as usize];
        let s = if self.pos & 1 == 0 { b >> 4 } else { b & 0xF };
        s >> (self.shift - 1)
    }
}

#[derive(Default, Clone)]
struct Noise {
    on: bool,
    dac: bool,
    timer: i32,
    lfsr: u16,
    shift: u8,
    narrow: bool,
    div: u8,
    len: u16,
    len_on: bool,
    vol: u8,
    env_init: u8,
    env_up: bool,
    env_period: u8,
    env_timer: u8,
}

impl Noise {
    fn period(&self) -> i32 {
        let d = if self.div == 0 { 8 } else { self.div as i32 * 16 };
        d << self.shift
    }
    fn clock(&mut self, n: i32) {
        self.timer -= n;
        while self.timer <= 0 {
            self.timer += self.period();
            let x = (self.lfsr & 1) ^ ((self.lfsr >> 1) & 1);
            self.lfsr = (self.lfsr >> 1) | (x << 14);
            if self.narrow {
                self.lfsr = (self.lfsr & !0x40) | (x << 6);
            }
        }
    }
    fn out(&self) -> u8 {
        if self.on && self.dac && self.lfsr & 1 == 0 {
            self.vol
        } else {
            0
        }
    }
}

pub struct Apu {
    on: bool,
    s1: Square,
    s2: Square,
    w: Wave,
    n: Noise,
    nr50: u8,
    nr51: u8,
    seq_timer: i32,
    seq_step: u8,
    acc: u32,
    /// stereo i16 samples waiting to be played
    pub out: Vec<i16>,
    // a gentle high-pass, like the real output capacitor
    cap_l: f32,
    cap_r: f32,
    regs: [u8; 0x30],
    /// output rate (what the sound card takes)
    pub rate: u32,
    pending: u32,
}

impl Apu {
    pub fn new() -> Apu {
        Apu {
            on: true,
            s1: Square::default(),
            s2: Square::default(),
            w: Wave::default(),
            n: Noise { lfsr: 0x7FFF, ..Default::default() },
            nr50: 0x77,
            nr51: 0xF3,
            seq_timer: 8192,
            seq_step: 0,
            acc: 0,
            out: Vec::with_capacity(4096),
            cap_l: 0.0,
            cap_r: 0.0,
            regs: [0; 0x30],
            rate: RATE,
            pending: 0,
        }
    }

    /// `clocks` at the normal 4 MHz rate pass. Work is done in batches; reads
    /// and writes catch up first, so the game never sees the difference.
    #[inline]
    pub fn step(&mut self, clocks: u32) {
        self.pending += clocks;
        if self.pending >= 64 {
            self.flush();
        }
    }

    fn flush(&mut self) {
        let clocks = std::mem::take(&mut self.pending);
        if clocks == 0 {
            return;
        }
        let n = clocks as i32;
        if self.on {
            self.s1.clock(n);
            self.s2.clock(n);
            self.w.clock(n);
            self.n.clock(n);
            self.seq_timer -= n;
            if self.seq_timer <= 0 {
                self.seq_timer += 8192;
                self.sequencer();
            }
        }
        self.acc += clocks * self.rate;
        while self.acc >= CLOCK {
            self.acc -= CLOCK;
            self.sample();
        }
    }

    fn sequencer(&mut self) {
        let s = self.seq_step;
        if s & 1 == 0 {
            self.s1.length();
            self.s2.length();
            if self.w.len_on && self.w.len > 0 {
                self.w.len -= 1;
                if self.w.len == 0 {
                    self.w.on = false;
                }
            }
            if self.n.len_on && self.n.len > 0 {
                self.n.len -= 1;
                if self.n.len == 0 {
                    self.n.on = false;
                }
            }
        }
        if s == 2 || s == 6 {
            self.s1.sweep();
        }
        if s == 7 {
            self.s1.envelope();
            self.s2.envelope();
            let ch = &mut self.n;
            if ch.env_period > 0 {
                if ch.env_timer > 0 {
                    ch.env_timer -= 1;
                }
                if ch.env_timer == 0 {
                    ch.env_timer = ch.env_period;
                    if ch.env_up && ch.vol < 15 {
                        ch.vol += 1;
                    } else if !ch.env_up && ch.vol > 0 {
                        ch.vol -= 1;
                    }
                }
            }
        }
        self.seq_step = (s + 1) & 7;
    }

    fn sample(&mut self) {
        if !self.on {
            self.out.push(0);
            self.out.push(0);
            return;
        }
        // each channel's DAC: 0..15 -> -1..1
        let dac = |v: u8, on: bool| if on { v as f32 / 7.5 - 1.0 } else { 0.0 };
        let ch = [dac(self.s1.out(), self.s1.dac), dac(self.s2.out(), self.s2.dac), dac(self.w.out(), self.w.dac), dac(self.n.out(), self.n.dac)];
        let (mut l, mut r) = (0.0, 0.0);
        for (i, c) in ch.iter().enumerate() {
            if self.nr51 & (1 << (i + 4)) != 0 {
                l += c;
            }
            if self.nr51 & (1 << i) != 0 {
                r += c;
            }
        }
        l *= ((self.nr50 >> 4) & 7) as f32 + 1.0;
        r *= (self.nr50 & 7) as f32 + 1.0;
        let (l, r) = (l / 32.0, r / 32.0);
        let ol = l - self.cap_l;
        self.cap_l = l - ol * 0.996;
        let or = r - self.cap_r;
        self.cap_r = r - or * 0.996;
        self.out.push((ol.clamp(-1.0, 1.0) * 24000.0) as i16);
        self.out.push((or.clamp(-1.0, 1.0) * 24000.0) as i16);
    }

    pub fn read(&mut self, a: u16) -> u8 {
        self.flush();
        // bits that always read 1, per register
        const OR: [u8; 0x17] = [0x80, 0x3F, 0x00, 0xFF, 0xBF, 0xFF, 0x3F, 0x00, 0xFF, 0xBF, 0x7F, 0xFF, 0x9F, 0xFF, 0xBF, 0xFF, 0xFF, 0x00, 0x00, 0xBF, 0x00, 0x00, 0x70];
        match a {
            0xFF26 => {
                (self.on as u8) << 7 | 0x70 | (self.s1.on as u8) | (self.s2.on as u8) << 1 | (self.w.on as u8) << 2 | (self.n.on as u8) << 3
            }
            0xFF10..=0xFF25 => self.regs[(a - 0xFF10) as usize] | OR[(a - 0xFF10) as usize],
            0xFF30..=0xFF3F => self.w.ram[(a - 0xFF30) as usize],
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, a: u16, v: u8) {
        self.flush();
        if (0xFF30..=0xFF3F).contains(&a) {
            self.w.ram[(a - 0xFF30) as usize] = v;
            return;
        }
        if a == 0xFF26 {
            let on = v & 0x80 != 0;
            if !on && self.on {
                // powering off clears every register
                let ram = self.w.ram;
                *self = Apu { on: false, out: std::mem::take(&mut self.out), rate: self.rate, ..Apu::new() };
                self.w.ram = ram;
            }
            self.on = on;
            return;
        }
        if !self.on || !(0xFF10..=0xFF25).contains(&a) {
            return;
        }
        self.regs[(a - 0xFF10) as usize] = v;
        match a {
            0xFF10 => {
                self.s1.sw_period = (v >> 4) & 7;
                self.s1.sw_down = v & 8 != 0;
                self.s1.sw_shift = v & 7;
            }
            0xFF11 | 0xFF16 => {
                let s = if a == 0xFF11 { &mut self.s1 } else { &mut self.s2 };
                s.duty = v >> 6;
                s.len = 64 - (v & 63) as u16;
            }
            0xFF12 | 0xFF17 => {
                let s = if a == 0xFF12 { &mut self.s1 } else { &mut self.s2 };
                s.env_init = v >> 4;
                s.env_up = v & 8 != 0;
                s.env_period = v & 7;
                s.dac = v & 0xF8 != 0;
                if !s.dac {
                    s.on = false;
                }
            }
            0xFF13 | 0xFF18 => {
                let s = if a == 0xFF13 { &mut self.s1 } else { &mut self.s2 };
                s.freq = (s.freq & 0x700) | v as u16;
            }
            0xFF14 | 0xFF19 => {
                let s = if a == 0xFF14 { &mut self.s1 } else { &mut self.s2 };
                s.freq = (s.freq & 0xFF) | ((v as u16 & 7) << 8);
                s.len_on = v & 0x40 != 0;
                if v & 0x80 != 0 {
                    s.trigger();
                }
            }
            0xFF1A => {
                self.w.dac = v & 0x80 != 0;
                if !self.w.dac {
                    self.w.on = false;
                }
            }
            0xFF1B => self.w.len = 256 - v as u16,
            0xFF1C => self.w.shift = match (v >> 5) & 3 {
                0 => 0,
                1 => 1,
                2 => 2,
                _ => 3,
            },
            0xFF1D => self.w.freq = (self.w.freq & 0x700) | v as u16,
            0xFF1E => {
                self.w.freq = (self.w.freq & 0xFF) | ((v as u16 & 7) << 8);
                self.w.len_on = v & 0x40 != 0;
                if v & 0x80 != 0 {
                    self.w.on = self.w.dac;
                    if self.w.len == 0 {
                        self.w.len = 256;
                    }
                    self.w.timer = (2048 - self.w.freq as i32) * 2;
                    self.w.pos = 0;
                }
            }
            0xFF20 => self.n.len = 64 - (v & 63) as u16,
            0xFF21 => {
                self.n.env_init = v >> 4;
                self.n.env_up = v & 8 != 0;
                self.n.env_period = v & 7;
                self.n.dac = v & 0xF8 != 0;
                if !self.n.dac {
                    self.n.on = false;
                }
            }
            0xFF22 => {
                self.n.shift = v >> 4;
                self.n.narrow = v & 8 != 0;
                self.n.div = v & 7;
            }
            0xFF23 => {
                self.n.len_on = v & 0x40 != 0;
                if v & 0x80 != 0 {
                    self.n.on = self.n.dac;
                    if self.n.len == 0 {
                        self.n.len = 64;
                    }
                    self.n.timer = self.n.period();
                    self.n.lfsr = 0x7FFF;
                    self.n.vol = self.n.env_init;
                    self.n.env_timer = self.n.env_period;
                }
            }
            0xFF24 => self.nr50 = v,
            0xFF25 => self.nr51 = v,
            _ => {}
        }
    }
}
