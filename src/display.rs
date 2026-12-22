//! Framebuffer output (/dev/fb0). Double-buffers with panning when the driver
//! allows it, otherwise waits for vsync and copies. On the PC it only keeps
//! the last frame so screenshots can be written.
use std::fs::OpenOptions;
use std::os::fd::AsRawFd;

use crate::gfx::Surface;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FbVar {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pixclock: u32,
    left_margin: u32,
    right_margin: u32,
    upper_margin: u32,
    lower_margin: u32,
    hsync_len: u32,
    vsync_len: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct FbFix {
    id: [u8; 16],
    smem_start: libc::c_ulong,
    smem_len: u32,
    type_: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: libc::c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

const FBIOGET_VSCREENINFO: libc::c_ulong = 0x4600;
const FBIOGET_FSCREENINFO: libc::c_ulong = 0x4602;
const FBIOPUT_VSCREENINFO: libc::c_ulong = 0x4601;
const FBIOPAN_DISPLAY: libc::c_ulong = 0x4606;
const FBIOBLANK: libc::c_ulong = 0x4611;
const FB_ACTIVATE_FORCE: u32 = 128;
/// Commit even while a DRM master (a running game) owns the display.
const FB_ACTIVATE_KD_TEXT: u32 = 512;
const FBIO_WAITFORVSYNC: libc::c_ulong = 0x40044620;

pub struct Display {
    fd: Option<std::fs::File>,
    mem: *mut u8,
    len: usize,
    var: FbVar,
    line: usize,
    pages: u32,
    page: u32,
    vsync_ok: bool,
    pan_ok: bool,
    takeovers: u32,
    force: u32,
    swap_rb: bool,
    rotate: bool,
    pub last: Option<Vec<u32>>,
    last_present: u64,
}

impl Display {
    pub fn open(host: bool) -> Display {
        Display::open_with(host, false)
    }

    /// Open over a running game (in-game menu): the mode set is forced even
    /// though the game is the DRM master.
    pub fn open_over_game() -> Display {
        Display::open_with(crate::util::paths().host, true)
    }

    fn open_with(host: bool, over_game: bool) -> Display {
        let mut d = Display {
            fd: None,
            mem: std::ptr::null_mut(),
            len: 0,
            var: FbVar::default(),
            line: 0,
            pages: 1,
            page: 0,
            vsync_ok: true,
            pan_ok: true,
            takeovers: 0,
            force: if over_game { FB_ACTIVATE_KD_TEXT } else { 0 },
            swap_rb: false,
            rotate: false,
            last: None,
            last_present: 0,
        };
        if host {
            return d;
        }
        let Ok(f) = OpenOptions::new().read(true).write(true).open("/dev/fb0") else {
            crate::logln!("fb0: cannot open");
            return d;
        };
        unsafe {
            let fd = f.as_raw_fd();
            let mut var = FbVar::default();
            let mut fix: FbFix = std::mem::zeroed();
            if libc::ioctl(fd, FBIOGET_VSCREENINFO as _, &mut var) != 0 || libc::ioctl(fd, FBIOGET_FSCREENINFO as _, &mut fix) != 0 {
                crate::logln!("fb0: ioctl failed");
                return d;
            }
            crate::logln!(
                "fb0: initial {}x{} virt {}x{} off {} bpp {} smem {} line {}",
                var.xres, var.yres, var.xres_virtual, var.yres_virtual, var.yoffset, var.bits_per_pixel, fix.smem_len, fix.line_length
            );
            let (_r_put, r_pan) = takeover(fd, &mut var, &mut fix, d.force);
            d.pan_ok = r_pan == 0;
            d.takeovers = 1;

            let len = fix.smem_len as usize;
            let mem = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0);
            if mem == libc::MAP_FAILED {
                crate::logln!("fb0: mmap failed");
                return d;
            }
            d.mem = mem as *mut u8;
            d.len = len;
            d.line = fix.line_length as usize;
            d.rotate = var.xres < var.yres;
            let frame = d.line * var.yres as usize;
            d.pages = if var.yres_virtual >= var.yres * 2 && len >= frame * 2 { 2 } else { 1 };
            d.swap_rb = var.bits_per_pixel == 32 && var.red.offset == 0;
            crate::logln!(
                "fb0: {}x{} virt {}x{} bpp {} line {} pages {} rgb-off {}/{}/{}",
                var.xres, var.yres, var.xres_virtual, var.yres_virtual, var.bits_per_pixel, d.line, d.pages,
                var.red.offset, var.green.offset, var.blue.offset
            );
            d.var = var;
        }
        d.fd = Some(f);
        d
    }

    pub fn present(&mut self, s: &Surface) {
        if self.mem.is_null() {
            self.last = Some(s.px.clone());
            return;
        }
        let fd = self.fd.as_ref().unwrap().as_raw_fd();
        let target = if self.pages == 2 { self.page ^ 1 } else { 0 };
        let frame = self.line * self.var.yres as usize;
        if self.pages == 1 && !self.pan_ok && self.vsync_ok {
            let zero: u32 = 0;
            if unsafe { libc::ioctl(fd, FBIO_WAITFORVSYNC as _, &zero) } != 0 {
                self.vsync_ok = false;
            }
        }
        unsafe {
            let base = self.mem.add(target as usize * frame);
            let xres = self.var.xres as i32;
            let yres = self.var.yres as i32;
            match self.var.bits_per_pixel {
                32 => {
                    if !self.rotate {
                        let w = s.w.min(xres) as usize;
                        for y in 0..s.h.min(yres) as usize {
                            let dst = base.add(y * self.line) as *mut u32;
                            let src = &s.px[y * s.w as usize..y * s.w as usize + w];
                            if self.swap_rb {
                                for (x, &p) in src.iter().enumerate() {
                                    *dst.add(x) = 0xFF000000 | ((p & 0xFF) << 16) | (p & 0xFF00) | ((p >> 16) & 0xFF);
                                }
                            } else {
                                for (x, &p) in src.iter().enumerate() {
                                    *dst.add(x) = p | 0xFF000000;
                                }
                            }
                        }
                    } else {
                        // panel is portrait: rotate 90° clockwise
                        for y in 0..yres.min(s.w) as usize {
                            let dst = base.add(y * self.line) as *mut u32;
                            for x in 0..xres.min(s.h) as usize {
                                let p = s.px[(s.h as usize - 1 - x) * s.w as usize + y];
                                *dst.add(x) = p | 0xFF000000;
                            }
                        }
                    }
                }
                16 => {
                    for y in 0..s.h.min(yres) as usize {
                        let dst = base.add(y * self.line) as *mut u16;
                        for x in 0..s.w.min(xres) as usize {
                            let p = s.px[y * s.w as usize + x];
                            *dst.add(x) = (((p >> 8) & 0xF800) | ((p >> 5) & 0x07E0) | ((p >> 3) & 0x001F)) as u16;
                        }
                    }
                }
                _ => {}
            }
            if self.pages == 1 {
                let mut v = self.var;
                v.yoffset = 0;
                // pan = commit this buffer to the panel; EBUSY means someone else
                // (boot logo, a DRM master) still owns the screen: grab it again
                if libc::ioctl(fd, FBIOPAN_DISPLAY as _, &v) != 0 && self.takeovers < 8 {
                    self.takeovers += 1;
                    let mut var = self.var;
                    let mut fix: FbFix = std::mem::zeroed();
                    libc::ioctl(fd, FBIOGET_FSCREENINFO as _, &mut fix);
                    let (_, r_pan) = takeover(fd, &mut var, &mut fix, self.force);
                    self.pan_ok = r_pan == 0;
                }
            }
            if self.pages == 2 {
                let mut v = self.var;
                v.yoffset = target * self.var.yres;
                if libc::ioctl(fd, FBIOPAN_DISPLAY as _, &v) == 0 {
                    self.page = target;
                } else {
                    // panning refused: fall back to single buffer from now on
                    self.pages = 1;
                    self.page = 0;
                    self.present(s);
                    return;
                }
            }
        }
        if self.last_present == 0 {
            crate::logln!("fb0: first frame shown (pan={} pages={})", self.pan_ok, self.pages);
        }
        self.last_present = crate::util::now_ms();
    }

    /// Clear the framebuffer (both pages) before handing the screen to a game.
    /// Raw copy of the whole framebuffer memory (to put a game's frame back).
    pub fn save_raw(&self) -> Option<Vec<u8>> {
        (!self.mem.is_null()).then(|| unsafe { std::slice::from_raw_parts(self.mem, self.len).to_vec() })
    }

    pub fn restore_raw(&mut self, data: &[u8]) {
        if !self.mem.is_null() && data.len() == self.len {
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), self.mem, self.len) };
        }
    }

    /// What fb0 shows right now as a surface (32 bpp only). None if it's
    /// all black (a game drawing through DRM leaves fb0 untouched).
    pub fn read_front(&self) -> Option<Surface> {
        if self.mem.is_null() || self.var.bits_per_pixel != 32 || self.rotate {
            return None;
        }
        let (w, h) = (self.var.xres as i32, self.var.yres as i32);
        let off = self.var.yoffset as usize * self.line;
        let mut s = Surface::new(w, h);
        let mut any = 0u32;
        for y in 0..h as usize {
            let row = unsafe { std::slice::from_raw_parts(self.mem.add(off + y * self.line) as *const u32, w as usize) };
            for (x, &p) in row.iter().enumerate() {
                let p = if self.swap_rb { (p & 0xFF00FF00) | (p & 0xFF) << 16 | (p >> 16) & 0xFF } else { p };
                any |= p & 0xFFFFFF;
                s.px[y * w as usize + x] = p | 0xFF000000;
            }
        }
        (any > 0x0A0A0A).then_some(s)
    }

    pub fn clear_hw(&mut self) {
        if !self.mem.is_null() {
            unsafe { std::ptr::write_bytes(self.mem, 0, self.len) };
            if self.page != 0 {
                let fd = self.fd.as_ref().unwrap().as_raw_fd();
                let mut v = self.var;
                v.yoffset = 0;
                unsafe { libc::ioctl(fd, FBIOPAN_DISPLAY as _, &v) };
                self.page = 0;
            }
        }
    }

    pub fn screenshot_png(&self, path: &std::path::Path) {
        if let Some(px) = &self.last {
            let mut rgb = Vec::with_capacity(px.len() * 3);
            for &p in px {
                rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
            if let Some(img) = image::RgbImage::from_raw(crate::W as u32, crate::H as u32, rgb) {
                let _ = img.save(path);
            }
        }
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        if !self.mem.is_null() {
            unsafe { libc::munmap(self.mem as *mut _, self.len) };
        }
    }
}

/// Make fb0 the buffer the panel scans out. On Rockchip the bootloader logo
/// stays up until someone sets a mode through fbdev (the Mali blob does this
/// for SDL apps): a forced FBIOPUT_VSCREENINFO runs drm_fb_helper_set_par,
/// which commits fb0 to the CRTC; the pan + unblank make sure it is live.
unsafe fn takeover(fd: i32, var: &mut FbVar, fix: &mut FbFix, extra: u32) -> (i32, i32) {
    let errno = || std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
    let frame = fix.line_length as u64 * var.yres as u64;
    let mut want = *var;
    want.xoffset = 0;
    want.yoffset = 0;
    want.pixclock = 0; // drm_fb_helper rejects anything else
    want.activate = FB_ACTIVATE_FORCE | extra;
    if fix.smem_len as u64 >= frame * 2 {
        want.yres_virtual = var.yres * 2; // double buffering, if the memory is there
    }
    let mut r_put = libc::ioctl(fd, FBIOPUT_VSCREENINFO as _, &want);
    let mut e_put = if r_put != 0 { errno() } else { 0 };
    if r_put != 0 && want.yres_virtual != var.yres_virtual {
        want.yres_virtual = var.yres_virtual;
        r_put = libc::ioctl(fd, FBIOPUT_VSCREENINFO as _, &want);
        e_put = if r_put != 0 { errno() } else { 0 };
    }
    libc::ioctl(fd, FBIOGET_VSCREENINFO as _, var as *mut FbVar);
    libc::ioctl(fd, FBIOGET_FSCREENINFO as _, fix as *mut FbFix);
    var.yoffset = 0;
    var.xoffset = 0;
    let r_pan = libc::ioctl(fd, FBIOPAN_DISPLAY as _, var as *const FbVar);
    let e_pan = if r_pan != 0 { errno() } else { 0 };
    let r_blank = libc::ioctl(fd, FBIOBLANK as _, 0 as libc::c_ulong);
    let e_blank = if r_blank != 0 { errno() } else { 0 };
    crate::logln!("fb0: takeover put={r_put}/{e_put} pan={r_pan}/{e_pan} unblank={r_blank}/{e_blank}");
    (r_put, r_pan)
}
