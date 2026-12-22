//! The Game Boy's CPU (Sharp SM83). Every memory access goes through the bus
//! and advances the rest of the machine by one M-cycle (4 clocks), so timers,
//! video and sound see accesses at the right moment.

pub trait Bus {
    /// One M-cycle passes (4 clocks; 2 in CGB double speed are handled by the bus).
    fn tick(&mut self);
    fn read(&mut self, a: u16) -> u8;
    fn write(&mut self, a: u16, v: u8);
    /// Interrupts requested and enabled (IE & IF & 0x1F).
    fn irq(&self) -> u8;
    fn ack(&mut self, bit: u8);
    /// STOP: switches speed on CGB when armed. Returns true if it did.
    fn stop(&mut self) -> bool {
        false
    }
}

const Z: u8 = 0x80;
const N: u8 = 0x40;
const H: u8 = 0x20;
const C: u8 = 0x10;

#[derive(Default, Clone)]
pub struct Cpu {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
    pub ime: bool,
    /// EI enables interrupts after the next instruction
    ei_delay: bool,
    pub halted: bool,
    halt_bug: bool,
}

impl Cpu {
    /// The state the boot ROM leaves (DMG or CGB).
    pub fn new(cgb: bool) -> Cpu {
        let mut c = Cpu { sp: 0xFFFE, pc: 0x0100, ..Default::default() };
        if cgb {
            (c.a, c.f, c.b, c.c, c.d, c.e, c.h, c.l) = (0x11, 0x80, 0x00, 0x00, 0xFF, 0x56, 0x00, 0x0D);
        } else {
            (c.a, c.f, c.b, c.c, c.d, c.e, c.h, c.l) = (0x01, 0xB0, 0x00, 0x13, 0x00, 0xD8, 0x01, 0x4D);
        }
        c
    }

    fn bc(&self) -> u16 {
        u16::from_be_bytes([self.b, self.c])
    }
    fn de(&self) -> u16 {
        u16::from_be_bytes([self.d, self.e])
    }
    fn hl(&self) -> u16 {
        u16::from_be_bytes([self.h, self.l])
    }
    fn set_bc(&mut self, v: u16) {
        [self.b, self.c] = v.to_be_bytes();
    }
    fn set_de(&mut self, v: u16) {
        [self.d, self.e] = v.to_be_bytes();
    }
    fn set_hl(&mut self, v: u16) {
        [self.h, self.l] = v.to_be_bytes();
    }
    fn af(&self) -> u16 {
        u16::from_be_bytes([self.a, self.f])
    }

    fn rd<B: Bus>(&mut self, b: &mut B, a: u16) -> u8 {
        b.tick();
        b.read(a)
    }
    fn wr<B: Bus>(&mut self, b: &mut B, a: u16, v: u8) {
        b.tick();
        b.write(a, v)
    }
    fn imm<B: Bus>(&mut self, b: &mut B) -> u8 {
        let v = self.rd(b, self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn imm16<B: Bus>(&mut self, b: &mut B) -> u16 {
        let lo = self.imm(b);
        let hi = self.imm(b);
        u16::from_le_bytes([lo, hi])
    }
    fn push<B: Bus>(&mut self, b: &mut B, v: u16) {
        b.tick();
        self.sp = self.sp.wrapping_sub(1);
        self.wr(b, self.sp, (v >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        self.wr(b, self.sp, v as u8);
    }
    fn pop<B: Bus>(&mut self, b: &mut B) -> u16 {
        let lo = self.rd(b, self.sp);
        self.sp = self.sp.wrapping_add(1);
        let hi = self.rd(b, self.sp);
        self.sp = self.sp.wrapping_add(1);
        u16::from_le_bytes([lo, hi])
    }

    /// register by its 3-bit code (6 = (HL))
    fn r8<B: Bus>(&mut self, b: &mut B, i: u8) -> u8 {
        match i {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => self.h,
            5 => self.l,
            6 => self.rd(b, self.hl()),
            _ => self.a,
        }
    }
    fn set_r8<B: Bus>(&mut self, b: &mut B, i: u8, v: u8) {
        match i {
            0 => self.b = v,
            1 => self.c = v,
            2 => self.d = v,
            3 => self.e = v,
            4 => self.h = v,
            5 => self.l = v,
            6 => {
                let a = self.hl();
                self.wr(b, a, v)
            }
            _ => self.a = v,
        }
    }
    fn r16(&self, i: u8) -> u16 {
        match i {
            0 => self.bc(),
            1 => self.de(),
            2 => self.hl(),
            _ => self.sp,
        }
    }
    fn set_r16(&mut self, i: u8, v: u16) {
        match i {
            0 => self.set_bc(v),
            1 => self.set_de(v),
            2 => self.set_hl(v),
            _ => self.sp = v,
        }
    }
    fn cond(&self, i: u8) -> bool {
        match i {
            0 => self.f & Z == 0,
            1 => self.f & Z != 0,
            2 => self.f & C == 0,
            _ => self.f & C != 0,
        }
    }
    fn flags(&mut self, z: bool, n: bool, h: bool, c: bool) {
        self.f = (z as u8) << 7 | (n as u8) << 6 | (h as u8) << 5 | (c as u8) << 4;
    }

    fn alu(&mut self, op: u8, v: u8) {
        let a = self.a;
        let cy = (self.f & C != 0) as u8;
        match op {
            0 | 1 => {
                let c = if op == 1 { cy } else { 0 };
                let r = a as u16 + v as u16 + c as u16;
                self.a = r as u8;
                self.flags(self.a == 0, false, (a & 0xF) + (v & 0xF) + c > 0xF, r > 0xFF);
            }
            2 | 3 | 7 => {
                let c = if op == 3 { cy } else { 0 };
                let r = (a as i16) - (v as i16) - (c as i16);
                let res = r as u8;
                self.flags(res == 0, true, ((a & 0xF) as i16) - ((v & 0xF) as i16) - (c as i16) < 0, r < 0);
                if op != 7 {
                    self.a = res;
                }
            }
            4 => {
                self.a &= v;
                self.flags(self.a == 0, false, true, false);
            }
            5 => {
                self.a ^= v;
                self.flags(self.a == 0, false, false, false);
            }
            _ => {
                self.a |= v;
                self.flags(self.a == 0, false, false, false);
            }
        }
    }

    fn add_sp<B: Bus>(&mut self, b: &mut B) -> u16 {
        let e = self.imm(b) as i8 as i16 as u16;
        let sp = self.sp;
        self.flags(false, false, (sp & 0xF) + (e & 0xF) > 0xF, (sp & 0xFF) + (e & 0xFF) > 0xFF);
        sp.wrapping_add(e)
    }

    /// One instruction (or one idle M-cycle when halted). Interrupts are taken here.
    pub fn step<B: Bus>(&mut self, b: &mut B) {
        let pending = b.irq();
        if self.halted {
            if pending != 0 {
                self.halted = false;
            } else {
                b.tick();
                return;
            }
        }
        if self.ime && pending != 0 {
            self.interrupt(b, pending);
            return;
        }
        if self.ei_delay {
            self.ei_delay = false;
            self.ime = true;
        }
        let op = self.imm(b);
        if self.halt_bug {
            self.halt_bug = false;
            self.pc = self.pc.wrapping_sub(1);
        }
        self.exec(b, op);
    }

    fn interrupt<B: Bus>(&mut self, b: &mut B, pending: u8) {
        self.ime = false;
        b.tick();
        b.tick();
        // the high byte is pushed first; IE may change under it (rare), so check again
        self.sp = self.sp.wrapping_sub(1);
        let pc = self.pc;
        self.wr(b, self.sp, (pc >> 8) as u8);
        let now = b.irq();
        let p = if now != 0 { now } else { pending };
        self.sp = self.sp.wrapping_sub(1);
        self.wr(b, self.sp, pc as u8);
        let bit = p.trailing_zeros() as u8;
        if now == 0 {
            self.pc = 0;
        } else {
            b.ack(bit);
            self.pc = 0x40 + bit as u16 * 8;
        }
        b.tick();
    }

    fn exec<B: Bus>(&mut self, b: &mut B, op: u8) {
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;
        match x {
            1 => {
                if op == 0x76 {
                    // HALT (with the bug: IME off and an interrupt already pending)
                    if !self.ime && b.irq() != 0 {
                        self.halt_bug = true;
                    } else {
                        self.halted = true;
                    }
                } else {
                    let v = self.r8(b, z);
                    self.set_r8(b, y, v);
                }
            }
            2 => {
                let v = self.r8(b, z);
                self.alu(y, v);
            }
            0 => self.x0(b, y, z),
            _ => self.x3(b, op, y, z),
        }
    }

    fn x0<B: Bus>(&mut self, b: &mut B, y: u8, z: u8) {
        let p = y >> 1;
        let q = y & 1;
        match z {
            0 => match y {
                0 => {}
                1 => {
                    let a = self.imm16(b);
                    let sp = self.sp;
                    self.wr(b, a, sp as u8);
                    self.wr(b, a.wrapping_add(1), (sp >> 8) as u8);
                }
                2 => {
                    // STOP: speed switch on CGB, else wait for a button (treated as a NOP)
                    self.imm(b);
                    b.stop();
                }
                3 => {
                    let e = self.imm(b) as i8;
                    b.tick();
                    self.pc = self.pc.wrapping_add(e as u16);
                }
                _ => {
                    let e = self.imm(b) as i8;
                    if self.cond(y - 4) {
                        b.tick();
                        self.pc = self.pc.wrapping_add(e as u16);
                    }
                }
            },
            1 => {
                if q == 0 {
                    let v = self.imm16(b);
                    self.set_r16(p, v);
                } else {
                    let hl = self.hl();
                    let v = self.r16(p);
                    let r = hl as u32 + v as u32;
                    let z = self.f & Z;
                    self.f = z | (((hl & 0xFFF) + (v & 0xFFF) > 0xFFF) as u8) << 5 | ((r > 0xFFFF) as u8) << 4;
                    b.tick();
                    self.set_hl(r as u16);
                }
            }
            2 => {
                let addr = match p {
                    0 => self.bc(),
                    1 => self.de(),
                    _ => self.hl(),
                };
                if p == 2 {
                    self.set_hl(addr.wrapping_add(1));
                } else if p == 3 {
                    self.set_hl(addr.wrapping_sub(1));
                }
                if q == 0 {
                    let a = self.a;
                    self.wr(b, addr, a);
                } else {
                    self.a = self.rd(b, addr);
                }
            }
            3 => {
                let v = self.r16(p);
                let v = if q == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) };
                b.tick();
                self.set_r16(p, v);
            }
            4 | 5 => {
                let v = self.r8(b, y);
                let (r, h) = if z == 4 { (v.wrapping_add(1), v & 0xF == 0xF) } else { (v.wrapping_sub(1), v & 0xF == 0) };
                self.set_r8(b, y, r);
                self.f = (self.f & C) | ((r == 0) as u8) << 7 | ((z == 5) as u8) << 6 | (h as u8) << 5;
            }
            6 => {
                let v = self.imm(b);
                self.set_r8(b, y, v);
            }
            _ => match y {
                0 => {
                    let c = self.a >> 7;
                    self.a = self.a.rotate_left(1);
                    self.flags(false, false, false, c != 0);
                }
                1 => {
                    let c = self.a & 1;
                    self.a = self.a.rotate_right(1);
                    self.flags(false, false, false, c != 0);
                }
                2 => {
                    let c = self.a >> 7;
                    self.a = self.a << 1 | ((self.f & C != 0) as u8);
                    self.flags(false, false, false, c != 0);
                }
                3 => {
                    let c = self.a & 1;
                    self.a = self.a >> 1 | ((self.f & C != 0) as u8) << 7;
                    self.flags(false, false, false, c != 0);
                }
                4 => {
                    // DAA
                    let mut a = self.a;
                    let mut c = self.f & C != 0;
                    if self.f & N == 0 {
                        if c || a > 0x99 {
                            a = a.wrapping_add(0x60);
                            c = true;
                        }
                        if self.f & H != 0 || a & 0xF > 9 {
                            a = a.wrapping_add(6);
                        }
                    } else {
                        if c {
                            a = a.wrapping_sub(0x60);
                        }
                        if self.f & H != 0 {
                            a = a.wrapping_sub(6);
                        }
                    }
                    self.a = a;
                    self.f = ((a == 0) as u8) << 7 | (self.f & N) | (c as u8) << 4;
                }
                5 => {
                    self.a = !self.a;
                    self.f = (self.f & (Z | C)) | N | H;
                }
                6 => self.f = (self.f & Z) | C,
                _ => self.f = (self.f & Z) | ((self.f & C) ^ C),
            },
        }
    }

    fn x3<B: Bus>(&mut self, b: &mut B, op: u8, y: u8, z: u8) {
        let p = y >> 1;
        let q = y & 1;
        match z {
            0 => match y {
                0..=3 => {
                    b.tick();
                    if self.cond(y) {
                        self.pc = self.pop(b);
                        b.tick();
                    }
                }
                4 => {
                    let a = 0xFF00 | self.imm(b) as u16;
                    let v = self.a;
                    self.wr(b, a, v);
                }
                5 => {
                    let v = self.add_sp(b);
                    b.tick();
                    b.tick();
                    self.sp = v;
                }
                6 => {
                    let a = 0xFF00 | self.imm(b) as u16;
                    self.a = self.rd(b, a);
                }
                _ => {
                    let v = self.add_sp(b);
                    b.tick();
                    self.set_hl(v);
                }
            },
            1 => {
                if q == 0 {
                    let v = self.pop(b);
                    match p {
                        0 => self.set_bc(v),
                        1 => self.set_de(v),
                        2 => self.set_hl(v),
                        _ => {
                            self.a = (v >> 8) as u8;
                            self.f = v as u8 & 0xF0;
                        }
                    }
                } else {
                    match p {
                        0 => {
                            self.pc = self.pop(b);
                            b.tick();
                        }
                        1 => {
                            self.pc = self.pop(b);
                            b.tick();
                            self.ime = true;
                        }
                        2 => self.pc = self.hl(),
                        _ => {
                            b.tick();
                            self.sp = self.hl();
                        }
                    }
                }
            }
            2 => match y {
                0..=3 => {
                    let a = self.imm16(b);
                    if self.cond(y) {
                        b.tick();
                        self.pc = a;
                    }
                }
                4 => {
                    let v = self.a;
                    self.wr(b, 0xFF00 | self.c as u16, v);
                }
                5 => {
                    let a = self.imm16(b);
                    let v = self.a;
                    self.wr(b, a, v);
                }
                6 => self.a = self.rd(b, 0xFF00 | self.c as u16),
                _ => {
                    let a = self.imm16(b);
                    self.a = self.rd(b, a);
                }
            },
            3 => match y {
                0 => {
                    let a = self.imm16(b);
                    b.tick();
                    self.pc = a;
                }
                1 => self.cb(b),
                6 => {
                    self.ime = false;
                    self.ei_delay = false;
                }
                7 => self.ei_delay = true,
                _ => self.illegal(op),
            },
            4 => {
                if y <= 3 {
                    let a = self.imm16(b);
                    if self.cond(y) {
                        let pc = self.pc;
                        self.push(b, pc);
                        self.pc = a;
                    }
                } else {
                    self.illegal(op);
                }
            }
            5 => {
                if q == 0 {
                    let v = match p {
                        0 => self.bc(),
                        1 => self.de(),
                        2 => self.hl(),
                        _ => self.af(),
                    };
                    self.push(b, v);
                } else if p == 0 {
                    let a = self.imm16(b);
                    let pc = self.pc;
                    self.push(b, pc);
                    self.pc = a;
                } else {
                    self.illegal(op);
                }
            }
            6 => {
                let v = self.imm(b);
                self.alu(y, v);
            }
            _ => {
                let pc = self.pc;
                self.push(b, pc);
                self.pc = y as u16 * 8;
            }
        }
    }

    /// Undefined opcodes lock the real CPU up; here it just stops.
    fn illegal(&mut self, _op: u8) {
        self.halted = true;
        self.ime = false;
        self.pc = self.pc.wrapping_sub(1);
    }

    fn cb<B: Bus>(&mut self, b: &mut B) {
        let op = self.imm(b);
        let x = op >> 6;
        let y = (op >> 3) & 7;
        let z = op & 7;
        let v = self.r8(b, z);
        match x {
            0 => {
                let c = self.f & C != 0;
                let (r, co) = match y {
                    0 => (v.rotate_left(1), v >> 7),
                    1 => (v.rotate_right(1), v & 1),
                    2 => (v << 1 | c as u8, v >> 7),
                    3 => (v >> 1 | (c as u8) << 7, v & 1),
                    4 => (v << 1, v >> 7),
                    5 => ((v as i8 >> 1) as u8, v & 1),
                    6 => (v.rotate_left(4), 0),
                    _ => (v >> 1, v & 1),
                };
                self.flags(r == 0, false, false, co != 0);
                self.set_r8(b, z, r);
            }
            1 => {
                self.f = (self.f & C) | (((v >> y) & 1 == 0) as u8) << 7 | H;
            }
            2 => self.set_r8(b, z, v & !(1 << y)),
            _ => self.set_r8(b, z, v | (1 << y)),
        }
    }
}
