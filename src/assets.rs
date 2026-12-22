//! Asynchronous image loading with an LRU cache under a memory budget.
//!
//!  * `get()` never blocks: a miss queues the file as urgent (it's on screen) and
//!    returns None; the caller draws a placeholder.
//!  * `want()` replaces the background prefetch list (neighbours of the selection).
//!  * The loader thread decodes QOI files (prerendered at install time, so there is
//!    no resizing or blurring at runtime) and wakes the UI's poll() through an eventfd.
//!  * Least recently drawn images are evicted when the budget is exceeded; anything
//!    drawn in the current frame is never evicted.
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};

use crate::gfx::Surface;

#[derive(Default)]
struct Queue {
    urgent: VecDeque<String>,
    prefetch: VecDeque<String>,
    quit: bool,
}

struct Entry {
    img: Option<Rc<Surface>>, // None = file missing / undecodable (negative cache)
    used: u64,
    bytes: usize,
}

pub struct Loader {
    q: Arc<(Mutex<Queue>, Condvar)>,
    rx: Receiver<(String, Option<Surface>)>,
    efd: i32,
    cache: HashMap<String, Entry>,
    inflight: HashSet<String>,
    urgent: HashSet<String>,
    bytes: usize,
    budget: usize,
    frame: u64,
    pub loads: u64,
}

fn bytes_of(s: &Surface) -> usize {
    s.px.len() * 4 + 64
}

impl Loader {
    pub fn new(budget_mb: usize) -> Loader {
        let q: Arc<(Mutex<Queue>, Condvar)> = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let (tx, rx) = channel::<(String, Option<Surface>)>();
        let efd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        let q2 = q.clone();
        std::thread::Builder::new()
            .name("loader".into())
            .spawn(move || loop {
                let job = {
                    let (m, cv) = &*q2;
                    let mut g = m.lock().unwrap();
                    loop {
                        if g.quit {
                            return;
                        }
                        if let Some(j) = g.urgent.pop_front().or_else(|| g.prefetch.pop_front()) {
                            break j;
                        }
                        g = cv.wait(g).unwrap();
                    }
                };
                let img = Surface::load_qoi(&PathBuf::from(&job));
                if tx.send((job, img)).is_err() {
                    return;
                }
                let one: u64 = 1;
                unsafe { libc::write(efd, &one as *const u64 as *const _, 8) };
            })
            .expect("loader thread");
        Loader {
            q,
            rx,
            efd,
            cache: HashMap::new(),
            inflight: HashSet::new(),
            urgent: HashSet::new(),
            bytes: 0,
            budget: budget_mb << 20,
            frame: 1,
            loads: 0,
        }
    }

    /// File descriptor that becomes readable when images have arrived.
    pub fn fd(&self) -> i32 {
        self.efd
    }

    /// Call once per drawn frame (things used in this frame are protected from eviction).
    pub fn begin_frame(&mut self) {
        self.frame += 1;
    }

    fn insert(&mut self, key: String, img: Option<Surface>) {
        let bytes = img.as_ref().map(bytes_of).unwrap_or(64);
        self.bytes += bytes;
        self.loads += 1;
        if let Some(old) = self.cache.insert(key, Entry { img: img.map(Rc::new), used: self.frame, bytes }) {
            self.bytes -= old.bytes;
        }
        self.evict();
    }

    fn evict(&mut self) {
        while self.bytes > self.budget {
            let victim = self
                .cache
                .iter()
                .filter(|(_, e)| e.used + 1 < self.frame)
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone());
            match victim {
                Some(k) => {
                    let e = self.cache.remove(&k).unwrap();
                    self.bytes -= e.bytes;
                }
                None => break,
            }
        }
    }

    /// Take finished loads. Returns true if something that is on screen arrived
    /// (prefetched images don't cause a redraw — no wasted frames).
    pub fn poll(&mut self) -> bool {
        let mut buf = 0u64;
        unsafe { libc::read(self.efd, &mut buf as *mut u64 as *mut _, 8) };
        let mut visible = false;
        while let Ok((k, img)) = self.rx.try_recv() {
            self.inflight.remove(&k);
            visible |= self.urgent.remove(&k);
            self.insert(k, img);
        }
        visible
    }

    /// Cached image, or None while it loads (queued as urgent).
    pub fn get(&mut self, path: &PathBuf) -> Option<Rc<Surface>> {
        let key = path.to_string_lossy().to_string();
        if let Some(e) = self.cache.get_mut(&key) {
            e.used = self.frame;
            return e.img.clone();
        }
        if self.urgent.insert(key.clone()) {
            self.inflight.insert(key.clone());
            let (m, cv) = &*self.q;
            let mut g = m.lock().unwrap();
            g.prefetch.retain(|k| *k != key);
            g.urgent.push_back(key);
            cv.notify_one();
        }
        None
    }

    /// Load right now on this thread (first frame, so nothing pops in at startup).
    pub fn get_sync(&mut self, path: &PathBuf) -> Option<Rc<Surface>> {
        let key = path.to_string_lossy().to_string();
        if !self.cache.contains_key(&key) && !self.inflight.contains(&key) {
            let img = Surface::load_qoi(path);
            self.insert(key.clone(), img);
        }
        self.get(path)
    }

    pub fn is_cached(&self, path: &PathBuf) -> bool {
        self.cache.contains_key(&*path.to_string_lossy())
    }

    /// Replace the background prefetch list (highest priority first).
    pub fn want(&mut self, paths: &[PathBuf]) {
        let (m, cv) = &*self.q;
        let mut g = m.lock().unwrap();
        // drop stale prefetches that never started
        for k in g.prefetch.drain(..) {
            if !self.urgent.contains(&k) {
                self.inflight.remove(&k);
            }
        }
        for p in paths {
            let key = p.to_string_lossy().to_string();
            if self.cache.contains_key(&key) {
                if let Some(e) = self.cache.get_mut(&key) {
                    e.used = e.used.max(self.frame.saturating_sub(1)); // keep warm
                }
                continue;
            }
            if self.inflight.insert(key.clone()) {
                g.prefetch.push_back(key);
            }
        }
        cv.notify_one();
    }

    /// Forget a file (it was regenerated or deleted).
    pub fn invalidate_prefix(&mut self, prefix: &str) {
        let keys: Vec<String> = self.cache.keys().filter(|k| k.starts_with(prefix)).cloned().collect();
        for k in keys {
            if let Some(e) = self.cache.remove(&k) {
                self.bytes -= e.bytes;
            }
        }
    }

    pub fn stats(&self) -> (usize, usize) {
        (self.cache.len(), self.bytes)
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        let (m, cv) = &*self.q;
        m.lock().unwrap().quit = true;
        cv.notify_all();
        unsafe { libc::close(self.efd) };
    }
}
