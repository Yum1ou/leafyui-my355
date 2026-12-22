//! Game Boy and Game Boy Color, written for LeafyUI: light on the CPU (one
//! frame is ~70k M-cycles of simple work) so the console can stay at its
//! lowest clock speed while playing.
pub mod apu;
pub mod cart;
pub mod cpu;
pub mod ppu;

use cart::Cart;
use cpu::{Bus, Cpu};
use ppu::Ppu;

/// Buttons as the joypad register sees them.
pub mod btn {
    pub const RIGHT: u8 = 1;
    pub const LEFT: u8 = 2;
    pub const UP: u8 = 4;
    pub const DOWN: u8 = 8;
    pub const A: u8 = 16;
    pub const B: u8 = 32;
    pub const SELECT: u8 = 64;
    pub const START: u8 = 128;
}

pub struct Machine {
    pub cart: Cart,
    pub ppu: Ppu,
    pub apu: apu::Apu,
    wram: Vec<u8>,
    wbank: usize,
    hram: [u8; 0x7F],
    ie: u8,
    iflag: u8,
    div: u16,
    tima: u8,
    tma: u8,
    tac: u8,
    tima_reload: u8,
    joyp: u8,
    pub buttons: u8,
    dma_src: u16,
    dma_left: u8,
    pub cgb: bool,
    double: bool,
    key1: u8,
    hdma_src: u16,
    hdma_dst: u16,
    hdma_len: u8,
    hdma_hblank: bool,
    hdma_on: bool,
    cycles: u64,
    serial: u8,
    /// bytes sent out of the link port (test ROMs print there)
    pub serial_out: Vec<u8>,
}

impl Machine {
    fn timer_bit(&self) -> u16 {
        match self.tac & 3 {
            0 => 1 << 9,
            1 => 1 << 3,
            2 => 1 << 5,
            _ => 1 << 7,
        }
    }

    fn set_div(&mut self, new: u16) {
        // TIMA counts on a falling edge of the selected DIV bit
        let bit = self.timer_bit();
        if self.tac & 4 != 0 && self.div & bit != 0 && new & bit == 0 {
            self.inc_tima();
        }
        self.div = new;
    }

    fn inc_tima(&mut self) {
        let (v, over) = self.tima.overflowing_add(1);
        self.tima = v;
        if over {
            self.tima_reload = 1;
        }
    }

    fn joyp_read(&self) -> u8 {
        let mut v = 0x0F;
        if self.joyp & 0x10 == 0 {
            v &= !(self.buttons & 0x0F);
        }
        if self.joyp & 0x20 == 0 {
            v &= !(self.buttons >> 4);
        }
        0xC0 | (self.joyp & 0x30) | v
    }

    fn io_read(&mut self, a: u16) -> u8 {
        match a {
            0xFF00 => self.joyp_read(),
            0xFF01 => self.serial,
            0xFF02 => 0x7E,
            0xFF04 => (self.div >> 8) as u8,
            0xFF05 => self.tima,
            0xFF06 => self.tma,
            0xFF07 => self.tac | 0xF8,
            0xFF0F => self.iflag | 0xE0,
            0xFF10..=0xFF3F => self.apu.read(a),
            0xFF46 => (self.dma_src >> 8) as u8,
            0xFF40..=0xFF4B | 0xFF4F | 0xFF68..=0xFF6B => self.ppu.read_reg(a),
            0xFF4D if self.cgb => self.key1 | 0x7E | (self.double as u8) << 7,
            0xFF55 if self.cgb => {
                if self.hdma_on {
                    self.hdma_len & 0x7F
                } else {
                    0xFF
                }
            }
            0xFF70 if self.cgb => self.wbank as u8 | 0xF8,
            _ => 0xFF,
        }
    }

    fn io_write(&mut self, a: u16, v: u8) {
        match a {
            0xFF00 => self.joyp = v & 0x30,
            0xFF01 => self.serial = v,
            0xFF02 => {
                if v & 0x81 == 0x81 {
                    self.serial_out.push(self.serial);
                    self.serial = 0xFF;
                    self.iflag |= 8;
                }
            }
            0xFF04 => self.set_div(0),
            0xFF05 => {
                self.tima = v;
                self.tima_reload = 0;
            }
            0xFF06 => self.tma = v,
            0xFF07 => {
                // changing the selected bit can make a falling edge too
                let old = self.tac & 4 != 0 && self.div & self.timer_bit() != 0;
                self.tac = v & 7;
                let new = self.tac & 4 != 0 && self.div & self.timer_bit() != 0;
                if old && !new {
                    self.inc_tima();
                }
            }
            0xFF0F => self.iflag = v & 0x1F,
            0xFF10..=0xFF3F => self.apu.write(a, v),
            0xFF46 => {
                self.dma_src = (v as u16) << 8;
                self.dma_left = 160;
            }
            0xFF40..=0xFF4B | 0xFF4F | 0xFF68..=0xFF6B => self.ppu.write_reg(a, v),
            0xFF4D if self.cgb => self.key1 = v & 1,
            0xFF51 => self.hdma_src = (self.hdma_src & 0x00FF) | (v as u16) << 8,
            0xFF52 => self.hdma_src = (self.hdma_src & 0xFF00) | (v as u16 & 0xF0),
            0xFF53 => self.hdma_dst = (self.hdma_dst & 0x00FF) | ((v as u16 & 0x1F) << 8),
            0xFF54 => self.hdma_dst = (self.hdma_dst & 0xFF00) | (v as u16 & 0xF0),
            0xFF55 if self.cgb => {
                if self.hdma_on && v & 0x80 == 0 {
                    // stop a running HBlank transfer
                    self.hdma_on = false;
                    self.hdma_len |= 0x80;
                    return;
                }
                self.hdma_len = v & 0x7F;
                if v & 0x80 != 0 {
                    self.hdma_on = true;
                    self.hdma_hblank = true;
                } else {
                    // general purpose: all at once
                    for _ in 0..=self.hdma_len {
                        self.hdma_block();
                    }
                    self.hdma_len = 0xFF;
                }
            }
            0xFF70 if self.cgb => self.wbank = (v & 7).max(1) as usize,
            _ => {}
        }
    }

    fn hdma_block(&mut self) {
        for _ in 0..16 {
            let b = self.peek(self.hdma_src);
            let d = 0x8000 | (self.hdma_dst & 0x1FFF);
            self.ppu.vram[self.ppu.vbk as usize][(d & 0x1FFF) as usize] = b;
            self.hdma_src = self.hdma_src.wrapping_add(1);
            self.hdma_dst = self.hdma_dst.wrapping_add(1);
        }
    }

    /// Read without side effects or timing (DMA, HDMA).
    fn peek(&self, a: u16) -> u8 {
        match a {
            0x0000..=0x7FFF | 0xA000..=0xBFFF => self.cart.read(a),
            0x8000..=0x9FFF => self.ppu.vram[self.ppu.vbk as usize][(a - 0x8000) as usize],
            0xC000..=0xCFFF | 0xE000..=0xEFFF => self.wram[(a & 0x0FFF) as usize],
            0xD000..=0xDFFF | 0xF000..=0xFDFF => self.wram[self.wbank * 0x1000 + (a & 0x0FFF) as usize],
            _ => 0xFF,
        }
    }
}

impl Bus for Machine {
    fn tick(&mut self) {
        // timer: the 16-bit divider moves 4 clocks every M-cycle
        if self.tima_reload > 0 {
            self.tima_reload = 0;
            self.tima = self.tma;
            self.iflag |= 4;
        }
        let d = self.div.wrapping_add(4);
        self.set_div(d);
        // OAM DMA: one byte an M-cycle
        if self.dma_left > 0 {
            let i = 160 - self.dma_left as u16;
            self.ppu.oam[i as usize] = self.peek(self.dma_src + i);
            self.dma_left -= 1;
        }
        // video and sound run at the normal rate, also when the CPU is doubled
        let dots = if self.double { 2 } else { 4 };
        self.iflag |= self.ppu.step(dots);
        self.apu.step(dots);
        if self.ppu.hblank {
            self.ppu.hblank = false;
            if self.hdma_on {
                self.hdma_block();
                if self.hdma_len == 0 {
                    self.hdma_on = false;
                    self.hdma_len = 0xFF;
                } else {
                    self.hdma_len -= 1;
                }
            }
        }
        self.cycles += dots as u64;
        self.cart.clock(dots as u64);
    }

    fn read(&mut self, a: u16) -> u8 {
        match a {
            0x8000..=0x9FFF => {
                if self.ppu.mode() == 3 {
                    0xFF
                } else {
                    self.ppu.vram[self.ppu.vbk as usize][(a - 0x8000) as usize]
                }
            }
            0xFE00..=0xFE9F => {
                if self.dma_left > 0 || self.ppu.mode() >= 2 && self.ppu.lcdc & 0x80 != 0 {
                    0xFF
                } else {
                    self.ppu.oam[(a - 0xFE00) as usize]
                }
            }
            0xFEA0..=0xFEFF => 0,
            0xFF00..=0xFF7F => self.io_read(a),
            0xFF80..=0xFFFE => self.hram[(a - 0xFF80) as usize],
            0xFFFF => self.ie,
            _ => self.peek(a),
        }
    }

    fn write(&mut self, a: u16, v: u8) {
        match a {
            0x0000..=0x7FFF | 0xA000..=0xBFFF => self.cart.write(a, v),
            0x8000..=0x9FFF => {
                if self.ppu.mode() != 3 || self.ppu.lcdc & 0x80 == 0 {
                    self.ppu.vram[self.ppu.vbk as usize][(a - 0x8000) as usize] = v;
                }
            }
            0xC000..=0xCFFF | 0xE000..=0xEFFF => self.wram[(a & 0x0FFF) as usize] = v,
            0xD000..=0xDFFF | 0xF000..=0xFDFF => self.wram[self.wbank * 0x1000 + (a & 0x0FFF) as usize] = v,
            0xFE00..=0xFE9F => {
                if self.dma_left == 0 && (self.ppu.mode() < 2 || self.ppu.lcdc & 0x80 == 0) {
                    self.ppu.oam[(a - 0xFE00) as usize] = v;
                }
            }
            0xFF00..=0xFF7F => self.io_write(a, v),
            0xFF80..=0xFFFE => self.hram[(a - 0xFF80) as usize] = v,
            0xFFFF => self.ie = v,
            _ => {}
        }
    }

    fn irq(&self) -> u8 {
        self.ie & self.iflag & 0x1F
    }

    fn ack(&mut self, bit: u8) {
        self.iflag &= !(1 << bit);
    }

    fn stop(&mut self) -> bool {
        if self.cgb && self.key1 & 1 != 0 {
            self.double = !self.double;
            self.key1 = 0;
            return true;
        }
        false
    }
}

pub struct GameBoy {
    pub cpu: Cpu,
    pub m: Machine,
}

impl GameBoy {
    pub fn new(rom: Vec<u8>) -> Result<GameBoy, String> {
        let cart = Cart::new(rom)?;
        let cgb = cart.cgb;
        let mut m = Machine {
            ppu: Ppu::new(cgb),
            apu: apu::Apu::new(),
            cart,
            wram: vec![0; 0x8000],
            wbank: 1,
            hram: [0; 0x7F],
            ie: 0,
            iflag: 0xE1,
            div: 0xABCC,
            tima: 0,
            tma: 0,
            tac: 0xF8,
            tima_reload: 0,
            joyp: 0x30,
            buttons: 0,
            dma_src: 0,
            dma_left: 0,
            cgb,
            double: false,
            key1: 0,
            hdma_src: 0,
            hdma_dst: 0,
            hdma_len: 0xFF,
            hdma_hblank: false,
            hdma_on: false,
            cycles: 0,
            serial: 0,
            serial_out: Vec::new(),
        };
        if !cgb {
            // DMG games on DMG colors
            m.ppu.cgb = false;
        }
        let _ = m.hdma_hblank;
        Ok(GameBoy { cpu: Cpu::new(cgb), m })
    }

    /// Runs until the next frame is drawn (or a frame's time with the LCD off).
    pub fn run_frame(&mut self) {
        let start = self.m.cycles;
        self.m.ppu.frame_done = false;
        while !self.m.ppu.frame_done && self.m.cycles - start < 70224 * 2 {
            let pressed = self.m.buttons;
            let _ = pressed;
            self.cpu.step(&mut self.m);
        }
    }

    pub fn set_buttons(&mut self, b: u8) {
        // a newly pressed button raises the joypad interrupt
        if b & !self.m.buttons != 0 {
            self.m.iflag |= 0x10;
        }
        self.m.buttons = b;
    }

    pub fn frame(&self) -> &[u32] {
        &self.m.ppu.frame
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    /// acid2 pictures to LEAFY_GBTEST/NAME.png, to look at
    #[test]
    fn acid2() {
        let Ok(dir) = std::env::var("LEAFY_GBTEST") else { return };
        for name in ["dmg-acid2.gb", "cgb-acid2.gbc"] {
            let rom = std::fs::read(format!("{dir}/{name}")).unwrap();
            let mut gb = GameBoy::new(rom).unwrap();
            for _ in 0..120 {
                gb.run_frame();
            }
            let mut rgba = Vec::new();
            for p in gb.frame() {
                rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
            }
            image::save_buffer(format!("{dir}/{name}.png"), &rgba, 160, 144, image::ColorType::Rgba8).unwrap();
        }
    }

    /// LEAFY_GBTEST=dir with blargg's cpu_instrs.gb and instr_timing.gb
    #[test]
    fn blargg() {
        let Ok(dir) = std::env::var("LEAFY_GBTEST") else { return };
        for name in ["cpu_instrs.gb", "instr_timing.gb"] {
            let rom = std::fs::read(format!("{dir}/{name}")).unwrap();
            let mut gb = GameBoy::new(rom).unwrap();
            let mut frames = 0;
            while frames < 60 * 60 {
                gb.run_frame();
                frames += 1;
                let out = String::from_utf8_lossy(&gb.m.serial_out);
                if out.contains("Passed all") || out.contains("Failed") || out.contains("Passed\n") && name != "cpu_instrs.gb" {
                    break;
                }
            }
            println!("== {name} ({frames} frames)\n{}", String::from_utf8_lossy(&gb.m.serial_out));
            assert!(String::from_utf8_lossy(&gb.m.serial_out).contains("Passed"), "{name} failed");
        }
    }
}
