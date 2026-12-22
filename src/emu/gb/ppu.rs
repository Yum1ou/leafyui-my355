//! Video: the LCD controller timing (456 clocks a line, 154 lines a frame), and
//! a line renderer for background, window and sprites, in DMG greys or CGB
//! colors. A line is drawn when the controller reaches its end of drawing.

pub const SW: usize = 160;
pub const SH: usize = 144;

pub struct Ppu {
    pub vram: [[u8; 0x2000]; 2],
    pub oam: [u8; 0xA0],
    pub lcdc: u8,
    pub stat: u8,
    pub scy: u8,
    pub scx: u8,
    pub ly: u8,
    pub lyc: u8,
    pub bgp: u8,
    pub obp0: u8,
    pub obp1: u8,
    pub wy: u8,
    pub wx: u8,
    pub vbk: u8,
    pub cgb: bool,
    bg_pal: [u8; 64],
    ob_pal: [u8; 64],
    bcps: u8,
    ocps: u8,
    dot: u32,
    mode: u8,
    win_line: u8,
    stat_line: bool,
    /// dot of the next mode change; registers written since force a full step
    next: u32,
    dirty: bool,
    /// palettes as screen colors, rebuilt when written
    bg_rgb: [u32; 32],
    ob_rgb: [u32; 32],
    pal_dirty: bool,
    /// 0xFFRRGGBB, ready to show
    pub frame: Vec<u32>,
    pub frame_done: bool,
    /// set when an HBlank starts (CGB HDMA moves a block then)
    pub hblank: bool,
    /// DMG colors (lightest first)
    pub shades: [u32; 4],
}

pub const IRQ_VBLANK: u8 = 1;
pub const IRQ_STAT: u8 = 2;

impl Ppu {
    pub fn new(cgb: bool) -> Ppu {
        Ppu {
            vram: [[0; 0x2000]; 2],
            oam: [0; 0xA0],
            lcdc: 0x91,
            stat: 0x85,
            scy: 0,
            scx: 0,
            ly: 0,
            lyc: 0,
            bgp: 0xFC,
            obp0: 0xFF,
            obp1: 0xFF,
            wy: 0,
            wx: 0,
            vbk: 0,
            cgb,
            bg_pal: [0xFF; 64],
            ob_pal: [0xFF; 64],
            bcps: 0,
            ocps: 0,
            dot: 0,
            mode: 2,
            win_line: 0,
            stat_line: false,
            next: 0,
            dirty: true,
            bg_rgb: [0; 32],
            ob_rgb: [0; 32],
            pal_dirty: true,
            frame: vec![0xFFFFFFFF; SW * SH],
            frame_done: false,
            hblank: false,
            shades: [0xFFE8F0E0, 0xFFA8B8A0, 0xFF586858, 0xFF182018],
        }
    }

    /// `clocks` dots pass (4 a CPU M-cycle, 2 in CGB double speed); returns
    /// the interrupt bits raised.
    pub fn step(&mut self, clocks: u32) -> u8 {
        if self.lcdc & 0x80 == 0 {
            return 0;
        }
        self.dot += clocks;
        // nothing changes until the next mode boundary
        if self.dot < self.next && !self.dirty {
            return 0;
        }
        self.dirty = false;
        let mut irq = 0;
        if self.dot >= 456 {
            self.dot -= 456;
            self.ly += 1;
            if self.ly == 144 {
                irq |= IRQ_VBLANK;
                self.frame_done = true;
            } else if self.ly == 154 {
                self.ly = 0;
                self.win_line = 0;
            }
        }
        let mode = if self.ly >= 144 {
            1
        } else if self.dot < 80 {
            2
        } else if self.dot < 252 {
            3
        } else {
            0
        };
        if mode != self.mode {
            self.mode = mode;
            if mode == 0 {
                self.draw_line();
                self.hblank = true;
            }
        }
        self.next = if self.ly >= 144 {
            456
        } else if self.dot < 80 {
            80
        } else if self.dot < 252 {
            252
        } else {
            456
        };
        irq | self.update_stat()
    }

    fn update_stat(&mut self) -> u8 {
        let coinc = self.ly == self.lyc;
        self.stat = (self.stat & 0xF8) | (coinc as u8) << 2 | self.mode;
        let line = (coinc && self.stat & 0x40 != 0)
            || (self.mode == 0 && self.stat & 0x08 != 0)
            || (self.mode == 1 && self.stat & 0x10 != 0)
            || (self.mode == 2 && self.stat & 0x20 != 0);
        // interrupts fire on the rising edge of the combined line
        let rise = line && !self.stat_line;
        self.stat_line = line;
        if rise {
            IRQ_STAT
        } else {
            0
        }
    }

    pub fn set_lcdc(&mut self, v: u8) {
        if v & 0x80 == 0 && self.lcdc & 0x80 != 0 {
            self.ly = 0;
            self.dot = 0;
            self.mode = 0;
            self.win_line = 0;
            self.stat &= 0xFC;
            self.dirty = true;
        } else if v & 0x80 != 0 && self.lcdc & 0x80 == 0 {
            self.dot = 0;
            self.mode = 2;
        }
        self.lcdc = v;
    }

    pub fn mode(&self) -> u8 {
        self.mode
    }

    pub fn read_reg(&self, a: u16) -> u8 {
        match a {
            0xFF40 => self.lcdc,
            0xFF41 => self.stat | 0x80,
            0xFF42 => self.scy,
            0xFF43 => self.scx,
            0xFF44 => self.ly,
            0xFF45 => self.lyc,
            0xFF47 => self.bgp,
            0xFF48 => self.obp0,
            0xFF49 => self.obp1,
            0xFF4A => self.wy,
            0xFF4B => self.wx,
            0xFF4F => self.vbk | 0xFE,
            0xFF68 => self.bcps | 0x40,
            0xFF69 => self.bg_pal[(self.bcps & 0x3F) as usize],
            0xFF6A => self.ocps | 0x40,
            0xFF6B => self.ob_pal[(self.ocps & 0x3F) as usize],
            _ => 0xFF,
        }
    }

    pub fn write_reg(&mut self, a: u16, v: u8) {
        self.dirty = true;
        if a >= 0xFF68 {
            self.pal_dirty = true;
        }
        match a {
            0xFF40 => self.set_lcdc(v),
            0xFF41 => self.stat = (self.stat & 0x07) | (v & 0x78),
            0xFF42 => self.scy = v,
            0xFF43 => self.scx = v,
            0xFF45 => self.lyc = v,
            0xFF47 => self.bgp = v,
            0xFF48 => self.obp0 = v,
            0xFF49 => self.obp1 = v,
            0xFF4A => self.wy = v,
            0xFF4B => self.wx = v,
            0xFF4F if self.cgb => self.vbk = v & 1,
            0xFF68 => self.bcps = v,
            0xFF69 => {
                self.bg_pal[(self.bcps & 0x3F) as usize] = v;
                if self.bcps & 0x80 != 0 {
                    self.bcps = 0x80 | ((self.bcps + 1) & 0x3F);
                }
            }
            0xFF6A => self.ocps = v,
            0xFF6B => {
                self.ob_pal[(self.ocps & 0x3F) as usize] = v;
                if self.ocps & 0x80 != 0 {
                    self.ocps = 0x80 | ((self.ocps + 1) & 0x3F);
                }
            }
            _ => {}
        }
    }

    fn cgb_color(pal: &[u8; 64], p: usize, c: usize) -> u32 {
        let i = p * 8 + c * 2;
        let v = pal[i] as u32 | (pal[i + 1] as u32) << 8;
        let (r, g, b) = (v & 31, (v >> 5) & 31, (v >> 10) & 31);
        // a little like the real screen: colors mixed a bit, never fully saturated
        let rr = (r * 26 + g * 4 + b * 2).min(960) >> 2;
        let gg = (g * 24 + b * 8).min(960) >> 2;
        let bb = (r * 6 + g * 4 + b * 22).min(960) >> 2;
        0xFF000000 | rr << 16 | gg << 8 | bb
    }

    fn refresh_palettes(&mut self) {
        self.pal_dirty = false;
        if self.cgb {
            for p in 0..8 {
                for c in 0..4 {
                    self.bg_rgb[p * 4 + c] = Self::cgb_color(&self.bg_pal, p, c);
                    self.ob_rgb[p * 4 + c] = Self::cgb_color(&self.ob_pal, p, c);
                }
            }
        }
    }

    fn draw_line(&mut self) {
        let y = self.ly as usize;
        if y >= SH {
            return;
        }
        if self.pal_dirty {
            self.refresh_palettes();
        }
        // per pixel: color index (0-3), and for CGB the BG priority bit
        let mut bg_idx = [0u8; SW + 8];
        let mut bg_pri = [false; SW + 8];
        let mut row = [0u32; SW + 8];
        let bg_on = self.lcdc & 1 != 0;
        let dmg_bg: [u32; 4] = std::array::from_fn(|i| self.shades[((self.bgp >> (i * 2)) & 3) as usize]);
        if bg_on || self.cgb {
            let win = self.lcdc & 0x20 != 0 && self.wy as usize <= y && self.wx <= 166;
            let wx = (self.wx as i32 - 7).max(0) as usize;
            let bg_end = if win { wx.min(SW) } else { SW };
            // one tile row (8 pixels) at a time, starting `skip` pixels into the first
            let fetch = |row: &mut [u32; SW + 8], bg_idx: &mut [u8; SW + 8], bg_pri: &mut [bool; SW + 8], map: usize, sx: usize, py: usize, from: usize, to: usize| {
                let mut x = from;
                let mut px = sx;
                while x < to {
                    let ti = map + (py / 8) * 32 + (px & 255) / 8;
                    let tile = self.vram[0][ti];
                    let attr = if self.cgb { self.vram[1][ti] } else { 0 };
                    let ty = if attr & 0x40 != 0 { 7 - (py & 7) } else { py & 7 };
                    let base = if self.lcdc & 0x10 != 0 { tile as usize * 16 } else { (0x1000i32 + (tile as i8 as i32) * 16) as usize };
                    let bank = ((attr >> 3) & 1) as usize;
                    let lo = self.vram[bank][base + ty * 2];
                    let hi = self.vram[bank][base + ty * 2 + 1];
                    let pal = (attr & 7) as usize * 4;
                    let mut tx = px & 7;
                    while tx < 8 && x < to {
                        let bit = if attr & 0x20 != 0 { tx } else { 7 - tx };
                        let ci = ((hi >> bit) & 1) << 1 | ((lo >> bit) & 1);
                        bg_idx[x] = ci;
                        bg_pri[x] = attr & 0x80 != 0;
                        row[x] = if self.cgb { self.bg_rgb[pal + ci as usize] } else { dmg_bg[ci as usize] };
                        tx += 1;
                        x += 1;
                        px += 1;
                    }
                }
            };
            let bg_map = if self.lcdc & 0x08 != 0 { 0x1C00 } else { 0x1800 };
            fetch(&mut row, &mut bg_idx, &mut bg_pri, bg_map, self.scx as usize, (y + self.scy as usize) & 255, 0, bg_end);
            if win && wx < SW {
                let win_map = if self.lcdc & 0x40 != 0 { 0x1C00 } else { 0x1800 };
                // WX below 7 scrolls the window's first tile off the left edge
                let skip = (7 - self.wx as i32).max(0) as usize;
                fetch(&mut row, &mut bg_idx, &mut bg_pri, win_map, skip, self.win_line as usize, wx, SW);
                self.win_line += 1;
            }
        } else {
            row.fill(self.shades[0]);
        }
        // sprites: up to 10 on the line, in OAM order (DMG: smaller x wins)
        if self.lcdc & 0x02 != 0 {
            let h = if self.lcdc & 0x04 != 0 { 16 } else { 8 };
            let mut list: Vec<usize> = Vec::with_capacity(10);
            for i in 0..40 {
                let sy = self.oam[i * 4] as i32 - 16;
                if (y as i32) >= sy && (y as i32) < sy + h {
                    list.push(i);
                    if list.len() == 10 {
                        break;
                    }
                }
            }
            if !self.cgb {
                list.sort_by_key(|&i| self.oam[i * 4 + 1]);
            }
            // draw back to front so the first in priority ends on top
            for &i in list.iter().rev() {
                let sy = self.oam[i * 4] as i32 - 16;
                let sx = self.oam[i * 4 + 1] as i32 - 8;
                let mut tile = self.oam[i * 4 + 2] as usize;
                let attr = self.oam[i * 4 + 3];
                let mut ty = (y as i32 - sy) as usize;
                if attr & 0x40 != 0 {
                    ty = h as usize - 1 - ty;
                }
                if h == 16 {
                    tile &= 0xFE;
                }
                let bank = if self.cgb { ((attr >> 3) & 1) as usize } else { 0 };
                let addr = tile * 16 + ty * 2;
                let lo = self.vram[bank][addr];
                let hi = self.vram[bank][addr + 1];
                for px in 0..8 {
                    let x = sx + px;
                    if !(0..SW as i32).contains(&x) {
                        continue;
                    }
                    let bit = if attr & 0x20 != 0 { px } else { 7 - px };
                    let ci = ((hi >> bit) & 1) << 1 | ((lo >> bit) & 1);
                    if ci == 0 {
                        continue;
                    }
                    let xi = x as usize;
                    let behind = attr & 0x80 != 0;
                    if self.cgb {
                        // BG priority only matters when the master switch (LCDC bit 0) is on
                        if bg_on && bg_idx[xi] != 0 && (behind || bg_pri[xi]) {
                            continue;
                        }
                        row[xi] = self.ob_rgb[(attr & 7) as usize * 4 + ci as usize];
                    } else {
                        if behind && bg_idx[xi] != 0 {
                            continue;
                        }
                        let pal = if attr & 0x10 != 0 { self.obp1 } else { self.obp0 };
                        row[xi] = self.shades[((pal >> (ci * 2)) & 3) as usize];
                    }
                }
            }
        }
        self.frame[y * SW..(y + 1) * SW].copy_from_slice(&row[..SW]);
    }
}

