//! Cartridges: ROM, the memory bank controllers games use (none, MBC1, MBC2,
//! MBC3 with its clock, MBC5) and battery-backed RAM kept in a .sav file.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mbc {
    None,
    Mbc1,
    Mbc2,
    Mbc3,
    Mbc5,
}

pub struct Cart {
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub mbc: Mbc,
    pub battery: bool,
    pub rtc: bool,
    pub cgb: bool,
    pub title: String,
    rom_bank: usize,
    ram_bank: usize,
    ram_on: bool,
    mode: u8,
    bank_hi: usize,
    /// MBC3 clock: seconds, minutes, hours, days (9 bits), halt and carry
    rtc_regs: [u8; 5],
    rtc_latched: [u8; 5],
    rtc_latch: u8,
    rtc_sub: u64,
    pub ram_dirty: bool,
}

impl Cart {
    pub fn new(rom: Vec<u8>) -> Result<Cart, String> {
        if rom.len() < 0x150 {
            return Err("ROM too small".into());
        }
        let kind = rom[0x147];
        let (mbc, battery, rtc) = match kind {
            0x00 | 0x08 | 0x09 => (Mbc::None, kind == 0x09, false),
            0x01..=0x03 => (Mbc::Mbc1, kind == 0x03, false),
            0x05 | 0x06 => (Mbc::Mbc2, kind == 0x06, false),
            0x0F..=0x13 => (Mbc::Mbc3, matches!(kind, 0x0F | 0x10 | 0x13), matches!(kind, 0x0F | 0x10)),
            0x19..=0x1E => (Mbc::Mbc5, matches!(kind, 0x1B | 0x1E), false),
            k => return Err(format!("cartridge type {k:#04x} not supported")),
        };
        let ram_size = match (mbc, rom[0x149]) {
            (Mbc::Mbc2, _) => 512,
            (_, 1) => 2 * 1024,
            (_, 2) => 8 * 1024,
            (_, 3) => 32 * 1024,
            (_, 4) => 128 * 1024,
            (_, 5) => 64 * 1024,
            _ => 0,
        };
        let title: String = rom[0x134..0x143].iter().take_while(|&&c| c != 0).filter(|c| c.is_ascii_graphic() || **c == b' ').map(|&c| c as char).collect();
        let cgb = rom[0x143] & 0x80 != 0;
        // round the ROM up to a power of two banks, so bank masks work
        let mut rom = rom;
        let banks = rom.len().div_ceil(0x4000).next_power_of_two().max(2);
        rom.resize(banks * 0x4000, 0xFF);
        Ok(Cart {
            rom,
            ram: vec![0xFF; ram_size],
            mbc,
            battery,
            rtc,
            cgb,
            title: title.trim().to_string(),
            rom_bank: 1,
            ram_bank: 0,
            ram_on: false,
            mode: 0,
            bank_hi: 0,
            rtc_regs: [0; 5],
            rtc_latched: [0; 5],
            rtc_latch: 0xFF,
            rtc_sub: 0,
            ram_dirty: false,
        })
    }

    fn rom_banks(&self) -> usize {
        self.rom.len() / 0x4000
    }

    pub fn read(&self, a: u16) -> u8 {
        let a = a as usize;
        match a {
            0x0000..=0x3FFF => {
                let bank = if self.mbc == Mbc::Mbc1 && self.mode == 1 { (self.bank_hi << 5) & (self.rom_banks() - 1) } else { 0 };
                self.rom[bank * 0x4000 + a]
            }
            0x4000..=0x7FFF => {
                let bank = self.cur_rom_bank();
                self.rom[bank * 0x4000 + (a - 0x4000)]
            }
            0xA000..=0xBFFF => {
                if !self.ram_on {
                    return 0xFF;
                }
                match self.mbc {
                    Mbc::Mbc2 => self.ram[(a - 0xA000) & 0x1FF] | 0xF0,
                    Mbc::Mbc3 if self.ram_bank >= 8 => self.rtc_latched.get(self.ram_bank - 8).copied().unwrap_or(0xFF),
                    _ => {
                        if self.ram.is_empty() {
                            return 0xFF;
                        }
                        let i = (self.cur_ram_bank() * 0x2000 + (a - 0xA000)) % self.ram.len();
                        self.ram[i]
                    }
                }
            }
            _ => 0xFF,
        }
    }

    fn cur_rom_bank(&self) -> usize {
        let n = self.rom_banks();
        match self.mbc {
            Mbc::None => 1,
            Mbc::Mbc1 => {
                let lo = if self.rom_bank & 0x1F == 0 { 1 } else { self.rom_bank & 0x1F };
                (lo | self.bank_hi << 5) & (n - 1)
            }
            Mbc::Mbc2 => (if self.rom_bank & 0xF == 0 { 1 } else { self.rom_bank & 0xF }) & (n - 1),
            Mbc::Mbc3 => (if self.rom_bank == 0 { 1 } else { self.rom_bank }) & (n - 1),
            Mbc::Mbc5 => self.rom_bank & (n - 1),
        }
    }

    fn cur_ram_bank(&self) -> usize {
        match self.mbc {
            Mbc::Mbc1 => {
                if self.mode == 1 {
                    self.bank_hi & 3
                } else {
                    0
                }
            }
            Mbc::Mbc3 | Mbc::Mbc5 => self.ram_bank,
            _ => 0,
        }
    }

    pub fn write(&mut self, a: u16, v: u8) {
        let a = a as usize;
        match (self.mbc, a) {
            (Mbc::None, _) if a < 0x8000 => {}
            (Mbc::Mbc2, 0x0000..=0x3FFF) => {
                if a & 0x100 == 0 {
                    self.ram_on = v & 0xF == 0xA;
                } else {
                    self.rom_bank = (v & 0xF) as usize;
                }
            }
            (_, 0x0000..=0x1FFF) => self.ram_on = v & 0xF == 0xA,
            (Mbc::Mbc1, 0x2000..=0x3FFF) => self.rom_bank = (v & 0x1F) as usize,
            (Mbc::Mbc3, 0x2000..=0x3FFF) => self.rom_bank = (v & 0x7F) as usize,
            (Mbc::Mbc5, 0x2000..=0x2FFF) => self.rom_bank = (self.rom_bank & 0x100) | v as usize,
            (Mbc::Mbc5, 0x3000..=0x3FFF) => self.rom_bank = (self.rom_bank & 0xFF) | ((v as usize & 1) << 8),
            (Mbc::Mbc1, 0x4000..=0x5FFF) => self.bank_hi = (v & 3) as usize,
            (Mbc::Mbc3, 0x4000..=0x5FFF) => self.ram_bank = (v & 0x0F) as usize,
            (Mbc::Mbc5, 0x4000..=0x5FFF) => self.ram_bank = (v & 0x0F) as usize,
            (Mbc::Mbc1, 0x6000..=0x7FFF) => self.mode = v & 1,
            (Mbc::Mbc3, 0x6000..=0x7FFF) => {
                if self.rtc_latch == 0 && v == 1 {
                    self.rtc_latched = self.rtc_regs;
                }
                self.rtc_latch = v;
            }
            (_, 0xA000..=0xBFFF) => {
                if !self.ram_on {
                    return;
                }
                match self.mbc {
                    Mbc::Mbc2 => {
                        self.ram[(a - 0xA000) & 0x1FF] = v & 0xF;
                        self.ram_dirty = true;
                    }
                    Mbc::Mbc3 if self.ram_bank >= 8 => {
                        if let Some(r) = self.rtc_regs.get_mut(self.ram_bank - 8) {
                            *r = v;
                            self.ram_dirty = true;
                        }
                    }
                    _ => {
                        if !self.ram.is_empty() {
                            let i = (self.cur_ram_bank() * 0x2000 + (a - 0xA000)) % self.ram.len();
                            self.ram[i] = v;
                            self.ram_dirty = true;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The MBC3 clock advances with emulated time (1 second = 4194304 clocks).
    pub fn clock(&mut self, cycles: u64) {
        if !self.rtc || self.rtc_regs[4] & 0x40 != 0 {
            return;
        }
        self.rtc_sub += cycles;
        while self.rtc_sub >= 4_194_304 {
            self.rtc_sub -= 4_194_304;
            self.rtc_second();
        }
    }

    fn rtc_second(&mut self) {
        let r = &mut self.rtc_regs;
        r[0] = r[0].wrapping_add(1);
        if r[0] == 60 {
            r[0] = 0;
            r[1] = r[1].wrapping_add(1);
            if r[1] == 60 {
                r[1] = 0;
                r[2] = r[2].wrapping_add(1);
                if r[2] == 24 {
                    r[2] = 0;
                    let days = (r[3] as u16 | ((r[4] as u16 & 1) << 8)) + 1;
                    r[3] = days as u8;
                    r[4] = (r[4] & 0xFE) | ((days >> 8) as u8 & 1);
                    if days > 511 {
                        r[3] = 0;
                        r[4] = (r[4] & 0xFE) | 0x80;
                    }
                }
            }
        }
    }

    /// Battery RAM (and the clock, with the time it was saved) for the .sav file.
    pub fn save_data(&self) -> Option<Vec<u8>> {
        if !self.battery {
            return None;
        }
        let mut v = self.ram.clone();
        if self.rtc {
            v.extend_from_slice(&self.rtc_regs);
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            v.extend_from_slice(&now.to_le_bytes());
        }
        Some(v)
    }

    pub fn load_save(&mut self, d: &[u8]) {
        let n = self.ram.len().min(d.len());
        self.ram[..n].copy_from_slice(&d[..n]);
        if self.rtc && d.len() >= self.ram.len() + 13 {
            let o = self.ram.len();
            self.rtc_regs.copy_from_slice(&d[o..o + 5]);
            let then = u64::from_le_bytes(d[o + 5..o + 13].try_into().unwrap());
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(then);
            // the clock kept running while the console was off
            for _ in 0..now.saturating_sub(then).min(86400 * 512) {
                if self.rtc_regs[4] & 0x40 != 0 {
                    break;
                }
                self.rtc_second();
            }
        }
    }
}
