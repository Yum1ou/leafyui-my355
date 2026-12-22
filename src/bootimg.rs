//! The console's boot partition, read and rebuilt without outside tools: an
//! Android boot image (header v0, SHA-1 id) whose "second" part is a Rockchip
//! resource image (RSCE) holding the boot logo and the charging pictures.
//! Only the pictures change; the kernel and the device trees are copied byte
//! for byte, and `rebuild` checks that before it returns anything.
use std::path::Path;

const MAGIC: &[u8; 8] = b"ANDROID!";
const BLOCK: usize = 512;

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn pad(n: usize, to: usize) -> usize {
    n.div_ceil(to) * to
}

pub struct Boot {
    /// the header page as it was (sizes and id are rewritten on build)
    header: Vec<u8>,
    page: usize,
    pub kernel: Vec<u8>,
    pub ramdisk: Vec<u8>,
    pub second: Vec<u8>,
}

impl Boot {
    pub fn parse(b: &[u8]) -> Result<Boot, String> {
        if b.len() < 2048 || &b[0..8] != MAGIC {
            return Err("not an Android boot image".into());
        }
        let ks = u32_at(b, 8) as usize;
        let rs = u32_at(b, 16) as usize;
        let ss = u32_at(b, 24) as usize;
        let page = u32_at(b, 36) as usize;
        let version = u32_at(b, 40);
        if version != 0 {
            return Err(format!("boot header version {version}"));
        }
        if ![2048, 4096].contains(&page) {
            return Err(format!("page size {page}"));
        }
        let ko = page;
        let ro = ko + pad(ks, page);
        let so = ro + pad(rs, page);
        if so + ss > b.len() || ks == 0 || ss == 0 {
            return Err("boot image truncated".into());
        }
        Ok(Boot {
            header: b[..page].to_vec(),
            page,
            kernel: b[ko..ko + ks].to_vec(),
            ramdisk: b[ro..ro + rs].to_vec(),
            second: b[so..so + ss].to_vec(),
        })
    }

    /// The mkbootimg "sha1" id: kernel, size, ramdisk, size, second, size.
    fn id(&self) -> [u8; 20] {
        let mut h = Sha1::new();
        for part in [&self.kernel, &self.ramdisk, &self.second] {
            h.update(part);
            h.update(&(part.len() as u32).to_le_bytes());
        }
        h.finish()
    }

    pub fn id_ok(&self) -> bool {
        self.header[576..596] == self.id()
    }

    pub fn build(&self) -> Vec<u8> {
        let mut hd = self.header.clone();
        hd[8..12].copy_from_slice(&(self.kernel.len() as u32).to_le_bytes());
        hd[16..20].copy_from_slice(&(self.ramdisk.len() as u32).to_le_bytes());
        hd[24..28].copy_from_slice(&(self.second.len() as u32).to_le_bytes());
        hd[576..608].fill(0);
        hd[576..596].copy_from_slice(&self.id());
        let mut out = hd;
        for part in [&self.kernel, &self.ramdisk, &self.second] {
            out.extend_from_slice(part);
            out.resize(pad(out.len(), self.page), 0);
        }
        out
    }

    /// Bytes the image takes in the partition (what was there after it stays).
    pub fn len(&self) -> usize {
        self.page + pad(self.kernel.len(), self.page) + pad(self.ramdisk.len(), self.page) + pad(self.second.len(), self.page)
    }
}

/// Rockchip resource image: a 512-byte header, a table of 512-byte entries,
/// then each file starting on a 512-byte block.
pub struct Rsce {
    header: Vec<u8>,
    pub files: Vec<(String, Vec<u8>)>,
}

impl Rsce {
    pub fn parse(b: &[u8]) -> Result<Rsce, String> {
        if b.len() < BLOCK || &b[0..4] != b"RSCE" {
            return Err("not a resource image".into());
        }
        let hs = b[8] as usize;
        let to = b[9] as usize;
        let es = b[10] as usize;
        let n = u32_at(b, 12) as usize;
        if hs != 1 || es != 1 || to == 0 || n == 0 || n > 64 {
            return Err(format!("unexpected resource table ({hs} {to} {es} {n})"));
        }
        let mut files = Vec::new();
        for i in 0..n {
            let o = (to + i * es) * BLOCK;
            let e = b.get(o..o + BLOCK).ok_or("resource table truncated")?;
            if &e[0..4] != b"ENTR" {
                return Err(format!("entry {i} is not ENTR"));
            }
            let name = String::from_utf8_lossy(&e[4..260]).trim_end_matches('\0').to_string();
            let off = u32_at(e, 260) as usize * BLOCK;
            let size = u32_at(e, 264) as usize;
            let data = b.get(off..off + size).ok_or_else(|| format!("{name} truncated"))?;
            if name.is_empty() || name.len() > 255 || e[268..].iter().any(|&x| x != 0) {
                return Err(format!("entry {i} unexpected"));
            }
            files.push((name, data.to_vec()));
        }
        Ok(Rsce { header: b[..BLOCK].to_vec(), files })
    }

    pub fn build(&self) -> Vec<u8> {
        let to = self.header[9] as usize;
        let n = self.files.len();
        let mut hd = self.header.clone();
        hd[12..16].copy_from_slice(&(n as u32).to_le_bytes());
        let mut out = hd;
        out.resize(to * BLOCK, 0);
        let mut off = to + n;
        let mut table = Vec::new();
        for (name, data) in &self.files {
            let mut e = vec![0u8; BLOCK];
            e[0..4].copy_from_slice(b"ENTR");
            e[4..4 + name.len()].copy_from_slice(name.as_bytes());
            e[260..264].copy_from_slice(&(off as u32).to_le_bytes());
            e[264..268].copy_from_slice(&(data.len() as u32).to_le_bytes());
            table.extend_from_slice(&e);
            off += data.len().div_ceil(BLOCK);
        }
        out.extend_from_slice(&table);
        for (_, data) in &self.files {
            out.extend_from_slice(data);
            out.resize(pad(out.len(), BLOCK), 0);
        }
        out
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.files.iter().find(|f| f.0 == name).map(|f| f.1.as_slice())
    }
}

/// Width and height stored in a BMP.
pub fn bmp_size(b: &[u8]) -> Option<(i32, i32)> {
    if b.len() < 26 || &b[0..2] != b"BM" {
        return None;
    }
    let w = u32_at(b, 18) as i32;
    let h = (u32_at(b, 22) as i32).abs();
    (w > 0 && h > 0 && w <= 1280 && h <= 1280).then_some((w, h))
}

/// The new image: `pictures` gives each picture by name and its old size, and
/// returns the new file (or None to keep it). Checks the result before it
/// returns: it parses back, its id is right, the kernel and every other file are
/// identical, and it fits `limit` bytes.
pub fn rebuild(cur: &[u8], limit: usize, pictures: &mut dyn FnMut(&str, (i32, i32)) -> Option<Vec<u8>>) -> Result<(Vec<u8>, usize), String> {
    let boot = Boot::parse(cur)?;
    if !boot.id_ok() {
        return Err("boot image id does not match".into());
    }
    if !boot.ramdisk.is_empty() {
        return Err("boot image has a ramdisk".into());
    }
    let res = Rsce::parse(&boot.second)?;
    // the parser must see exactly what is there: unchanged it builds the same bytes
    if res.build() != boot.second || boot.build() != cur[..boot.len()] {
        return Err("boot image does not rebuild the same".into());
    }
    let mut new_res = Rsce { header: res.header.clone(), files: Vec::new() };
    let mut changed = 0;
    for (name, data) in &res.files {
        let repl = if name.ends_with(".bmp") { bmp_size(data).and_then(|s| pictures(name, s)) } else { None };
        if repl.is_some() {
            changed += 1;
        }
        new_res.files.push((name.clone(), repl.unwrap_or_else(|| data.clone())));
    }
    if changed == 0 {
        return Err("no pictures to replace".into());
    }
    let second = new_res.build();
    let new = Boot { header: boot.header.clone(), page: boot.page, kernel: boot.kernel.clone(), ramdisk: Vec::new(), second };
    let out = new.build();
    if out.len() > limit {
        return Err(format!("image too big ({} > {limit})", out.len()));
    }
    // read it back the way the console will
    let chk = Boot::parse(&out)?;
    let chk_res = Rsce::parse(&chk.second)?;
    if !chk.id_ok() || chk.kernel != boot.kernel || chk.header[..8] != boot.header[..8] || chk.header[28..576] != boot.header[28..576] {
        return Err("new image check failed".into());
    }
    for ((a, ad), (b, bd)) in res.files.iter().zip(&chk_res.files) {
        let want = new_res.get(b).unwrap_or(&[]);
        if a != b || (!a.ends_with(".bmp") && ad != bd) || want != bd.as_slice() {
            return Err(format!("{a} check failed"));
        }
    }
    Ok((out, changed))
}

// -------------------------------------------------------------------- SHA-1
struct Sha1 {
    h: [u32; 5],
    buf: Vec<u8>,
    len: u64,
}

impl Sha1 {
    fn new() -> Sha1 {
        Sha1 { h: [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0], buf: Vec::with_capacity(64), len: 0 }
    }

    fn update(&mut self, mut d: &[u8]) {
        self.len += d.len() as u64;
        if !self.buf.is_empty() {
            let take = (64 - self.buf.len()).min(d.len());
            self.buf.extend_from_slice(&d[..take]);
            d = &d[take..];
            if self.buf.len() == 64 {
                let b: [u8; 64] = self.buf[..].try_into().unwrap();
                self.block(&b);
                self.buf.clear();
            }
        }
        while d.len() >= 64 {
            self.block(d[..64].try_into().unwrap());
            d = &d[64..];
        }
        self.buf.extend_from_slice(d);
    }

    fn block(&mut self, b: &[u8; 64]) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut bb, mut c, mut d, mut e] = self.h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((bb & c) | (!bb & d), 0x5A827999),
                20..=39 => (bb ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((bb & c) | (bb & d) | (c & d), 0x8F1BBCDC),
                _ => (bb ^ c ^ d, 0xCA62C1D6u32),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = bb.rotate_left(30);
            bb = a;
            a = t;
        }
        for (h, v) in self.h.iter_mut().zip([a, bb, c, d, e]) {
            *h = h.wrapping_add(v);
        }
    }

    fn finish(mut self) -> [u8; 20] {
        let bits = self.len * 8;
        self.update(&[0x80]);
        while self.buf.len() != 56 {
            self.update(&[0]);
        }
        self.update(&bits.to_be_bytes());
        let mut out = [0u8; 20];
        for (i, h) in self.h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&h.to_be_bytes());
        }
        out
    }
}

/// `leafyui bootimg CUR NEW`: CUR as read from the partition, NEW to write.
pub fn cmd(cur: &Path, out: &Path, limit: usize, th: &crate::theme::Theme) -> Result<usize, String> {
    let b = std::fs::read(cur).map_err(|e| format!("read {}: {e}", cur.display()))?;
    let mut pics = |name: &str, size: (i32, i32)| crate::bootart::picture(name, size, th);
    let (img, n) = rebuild(&b, limit, &mut pics)?;
    std::fs::write(out, &img).map_err(|e| e.to_string())?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_known() {
        let mut h = Sha1::new();
        h.update(b"abc");
        let hex: String = h.finish().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
        let mut h = Sha1::new();
        for _ in 0..1000 {
            h.update(&[b'a'; 1000]);
        }
        let hex: String = h.finish().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    }

    /// With LEAFY_BOOTIMG=path to a real boot image: it rebuilds byte for byte.
    #[test]
    fn real_image() {
        let Ok(p) = std::env::var("LEAFY_BOOTIMG") else { return };
        let b = std::fs::read(p).unwrap();
        let boot = Boot::parse(&b).unwrap();
        assert!(boot.id_ok());
        let res = Rsce::parse(&boot.second).unwrap();
        assert_eq!(res.build(), boot.second);
        assert_eq!(boot.build(), b[..boot.len()]);
        let mut pics = |_: &str, (w, h): (i32, i32)| Some(crate::bootart::bmp8(&crate::gfx::Surface::new(w, h)));
        let (img, n) = rebuild(&b, b.len(), &mut pics).unwrap();
        assert_eq!(n, 9);
        assert!(Boot::parse(&img).unwrap().id_ok());
    }
}
