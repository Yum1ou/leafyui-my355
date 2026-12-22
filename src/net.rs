//! Wi-Fi (wpa_supplicant through wpa_cli) and Bluetooth (bluetoothctl).
//! All commands run on one worker thread so the UI never waits for them;
//! the UI reads a shared snapshot and redraws when its generation changes.
//! On the host a small fake world is simulated (for screenshots).
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::icons as ic;
use crate::util::{now_ms, paths};

#[derive(Clone, Debug, Default)]
pub struct WifiNet {
    pub ssid: String,
    pub signal: i32, // dBm
    pub secure: bool,
    pub saved: bool,
    pub connected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct BtDev {
    pub mac: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    pub icon: String, // bluez "Icon:" (audio-headset, input-gaming, ...)
}

impl BtDev {
    pub fn glyph(&self) -> char {
        let i = self.icon.as_str();
        if i.starts_with("audio") {
            ic::HEADPHONES
        } else if i.contains("gaming") || i.contains("joystick") {
            ic::SPORTS_ESPORTS
        } else if i.contains("keyboard") {
            ic::KEYBOARD
        } else if i.contains("phone") {
            ic::DEVICES
        } else {
            ic::BLUETOOTH
        }
    }
    pub fn is_audio(&self) -> bool {
        self.icon.starts_with("audio")
    }
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub wifi_on: bool,
    pub ssid: Option<String>,
    pub ip: Option<String>,
    pub signal: i32,
    pub nets: Vec<WifiNet>,
    pub scanning: bool,
    pub connecting: Option<String>,
    pub bt_on: bool,
    pub bt_devs: Vec<BtDev>,
    pub bt_scanning: bool,
    pub bt_busy: Option<String>,
    pub msg: Option<String>,
    pub gen: u64,
}

enum Cmd {
    WifiOn(bool),
    WifiScan,
    WifiStatus,
    WifiConnect(String, Option<String>),
    WifiForget(String),
    BtOn(bool),
    BtScan,
    BtRefresh,
    BtPair(String),
    BtConnect(String),
    BtDisconnect(String),
    BtRemove(String),
    Quit,
}

pub struct Net {
    st: Arc<Mutex<State>>,
    snap: State,
    tx: Sender<Cmd>,
    last_status: u64,
}

impl Net {
    pub fn new() -> Net {
        let s = crate::theme::settings();
        let st = Arc::new(Mutex::new(State { wifi_on: s.wifi, bt_on: s.bt, ..Default::default() }));
        let (tx, rx) = channel();
        let st2 = st.clone();
        let host = paths().host;
        std::thread::spawn(move || worker(st2, rx, host));
        let snap = st.lock().unwrap().clone();
        let n = Net { snap, st, tx, last_status: 0 };
        if s.wifi {
            n.send(Cmd::WifiStatus);
        }
        if s.bt {
            n.send(Cmd::BtRefresh);
        }
        n
    }

    fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    /// Pull the worker's latest state. True when something visible changed.
    pub fn poll(&mut self) -> bool {
        let now = now_ms();
        if self.snap.wifi_on && now - self.last_status > 15_000 {
            self.last_status = now;
            self.send(Cmd::WifiStatus);
        }
        let g = self.st.lock().unwrap();
        if g.gen != self.snap.gen {
            self.snap = g.clone();
            return true;
        }
        false
    }

    /// Something in flight (the UI polls a bit faster then).
    pub fn busy(&self) -> bool {
        self.snap.scanning || self.snap.connecting.is_some() || self.snap.bt_scanning || self.snap.bt_busy.is_some()
    }

    pub fn state(&self) -> &State {
        &self.snap
    }

    /// A message for a toast (error or success), taken once.
    pub fn take_msg(&mut self) -> Option<String> {
        let m = self.st.lock().unwrap().msg.take();
        self.snap.msg = None;
        m
    }

    // ---- Wi-Fi
    pub fn wifi_on(&self) -> bool {
        self.snap.wifi_on
    }
    pub fn wifi_enable(&mut self, on: bool) {
        self.snap.wifi_on = on;
        self.st.lock().unwrap().wifi_on = on;
        self.send(Cmd::WifiOn(on));
    }
    pub fn wifi_ssid(&self) -> Option<String> {
        self.snap.ssid.clone()
    }
    pub fn wifi_icon(&self) -> char {
        if !self.snap.wifi_on {
            return ic::WIFI_OFF;
        }
        if self.snap.ssid.is_none() {
            return ic::WIFI;
        }
        signal_icon(self.snap.signal)
    }
    pub fn wifi_scan(&self) {
        if self.snap.wifi_on {
            self.send(Cmd::WifiScan);
        }
    }
    pub fn wifi_connect(&self, ssid: &str, psk: Option<String>) {
        self.st.lock().unwrap().connecting = Some(ssid.to_string());
        self.send(Cmd::WifiConnect(ssid.to_string(), psk));
    }
    pub fn wifi_forget(&self, ssid: &str) {
        self.send(Cmd::WifiForget(ssid.to_string()));
    }

    // ---- Bluetooth
    pub fn bt_on(&self) -> bool {
        self.snap.bt_on
    }
    pub fn bt_enable(&mut self, on: bool) {
        self.snap.bt_on = on;
        self.st.lock().unwrap().bt_on = on;
        self.send(Cmd::BtOn(on));
    }
    pub fn bt_connected(&self) -> bool {
        self.snap.bt_devs.iter().any(|d| d.connected)
    }
    pub fn bt_connected_name(&self) -> Option<String> {
        self.snap.bt_devs.iter().find(|d| d.connected).map(|d| d.name.clone())
    }
    pub fn bt_refresh(&self) {
        if self.snap.bt_on {
            self.send(Cmd::BtRefresh);
        }
    }
    pub fn bt_scan(&self) {
        if self.snap.bt_on {
            self.send(Cmd::BtScan);
        }
    }
    /// Pair (if needed) and connect, or disconnect when already connected.
    pub fn bt_activate(&self, mac: &str) {
        let Some(d) = self.snap.bt_devs.iter().find(|d| d.mac == mac) else { return };
        self.st.lock().unwrap().bt_busy = Some(mac.to_string());
        self.send(if d.connected {
            Cmd::BtDisconnect(mac.into())
        } else if d.paired {
            Cmd::BtConnect(mac.into())
        } else {
            Cmd::BtPair(mac.into())
        });
    }
    pub fn bt_remove(&self, mac: &str) {
        self.send(Cmd::BtRemove(mac.to_string()));
    }

    pub fn shutdown(&self) {
        self.send(Cmd::Quit);
    }
}

pub fn signal_icon(dbm: i32) -> char {
    if dbm >= -55 {
        ic::SIGNAL_WIFI_4_BAR
    } else if dbm >= -67 {
        ic::NETWORK_WIFI_3_BAR
    } else if dbm >= -78 {
        ic::NETWORK_WIFI_2_BAR
    } else {
        ic::NETWORK_WIFI_1_BAR
    }
}

// ------------------------------------------------------------------ worker
/// A line to logs/net.log (with the scripts' output), not the UI log.
macro_rules! nlog {
    ($($t:tt)*) => { net_log(&format!($($t)*)) };
}


fn update(st: &Arc<Mutex<State>>, f: impl FnOnce(&mut State)) {
    let mut g = st.lock().unwrap();
    f(&mut g);
    g.gen += 1;
}

/// A system tool by full path: the UI's PATH on the stock firmware can miss sbin.
fn tool(prog: &str) -> String {
    for d in ["/usr/bin", "/usr/sbin", "/bin", "/sbin", "/usr/local/bin", "/usr/miyoo/bin"] {
        let p = format!("{d}/{prog}");
        if std::path::Path::new(&p).exists() {
            return p;
        }
    }
    prog.to_string()
}

fn run(prog: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(tool(prog)).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// wpa_supplicant's control socket: ours, or the one the firmware started.
fn wpa_dir() -> &'static str {
    for d in ["/var/run/wpa_supplicant", "/run/wpa_supplicant", "/etc/wifi/sockets", "/tmp/wpa_supplicant", "/data/misc/wifi/sockets"] {
        if std::path::Path::new(d).join("wlan0").exists() {
            return d;
        }
    }
    "/var/run/wpa_supplicant"
}

fn wpa(args: &[&str]) -> Option<String> {
    let mut a = vec!["-p", wpa_dir(), "-i", "wlan0"];
    a.extend_from_slice(args);
    run("wpa_cli", &a)
}

fn net_log(line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(paths().sys.join("logs/net.log")) {
        let _ = writeln!(f, "{line}");
    }
}

fn script(name: &str, arg: &str) {
    let p = paths().sys.join("bin").join(name);
    // what the script says goes to logs/net.log, for when something doesn't work
    let log = std::fs::OpenOptions::new().create(true).append(true).open(paths().sys.join("logs/net.log")).ok();
    let (o, e) = match log.as_ref().and_then(|f| Some((f.try_clone().ok()?, f.try_clone().ok()?))) {
        Some((a, b)) => (Stdio::from(a), Stdio::from(b)),
        None => (Stdio::null(), Stdio::null()),
    };
    if let Some(mut f) = log {
        use std::io::Write;
        let _ = writeln!(f, "== {name} {arg}");
    }
    let _ = Command::new("sh").arg(p).arg(arg).stdin(Stdio::null()).stdout(o).stderr(e).status();
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

/// wpa_cli prints SSIDs with \xNN escapes for non-ASCII bytes.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1] == b'x' {
            if let Ok(v) = u8::from_str_radix(&s[i + 2..i + 4], 16) {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn saved_networks() -> Vec<(String, String, bool)> {
    // "network id / ssid / bssid / flags"
    wpa(&["list_networks"])
        .unwrap_or_default()
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() >= 2).then(|| (f[0].to_string(), unescape(f[1]), f.get(3).is_some_and(|x| x.contains("CURRENT"))))
        })
        .collect()
}

fn wifi_status(st: &Arc<Mutex<State>>) {
    let s = wpa(&["status"]).unwrap_or_default();
    let get = |k: &str| s.lines().find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix('='))).map(|v| v.to_string());
    let done = get("wpa_state").as_deref() == Some("COMPLETED");
    let ssid = if done { get("ssid").map(|s| unescape(&s)) } else { None };
    let ip = get("ip_address");
    let sig = wpa(&["signal_poll"]).and_then(|o| o.lines().find_map(|l| l.strip_prefix("RSSI=").and_then(|v| v.trim().parse::<i32>().ok()))).unwrap_or(-60);
    update(st, |g| {
        g.ssid = ssid.clone();
        g.ip = ip;
        g.signal = sig;
        for n in g.nets.iter_mut() {
            n.connected = Some(&n.ssid) == ssid.as_ref();
        }
    });
}

fn wifi_scan(st: &Arc<Mutex<State>>) {
    update(st, |g| g.scanning = true);
    // the adapter can be busy right after it comes up: ask again, then wait
    // for results (the RTL8189 takes a few seconds for all channels)
    let mut results = String::new();
    for i in 0..10 {
        if i % 4 == 0 {
            let r = wpa(&["scan"]).unwrap_or_default();
            if i == 0 && !r.contains("OK") {
                nlog!("wifi: scan said {:?} (socket {})", r.trim(), wpa_dir());
            }
        }
        std::thread::sleep(Duration::from_millis(1000));
        results = wpa(&["scan_results"]).unwrap_or_default();
        if i >= 2 && results.lines().count() > 1 {
            break;
        }
    }
    nlog!("wifi: {} networks", results.lines().count().saturating_sub(1));
    let saved = saved_networks();
    let mut nets: Vec<WifiNet> = Vec::new();
    for l in results.lines().skip(1) {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 5 || f[4].is_empty() {
            continue;
        }
        let ssid = unescape(f[4]);
        let signal = f[2].parse().unwrap_or(-90);
        let secure = f[3].contains("WPA") || f[3].contains("WEP") || f[3].contains("SAE");
        match nets.iter_mut().find(|n| n.ssid == ssid) {
            Some(n) => n.signal = n.signal.max(signal),
            None => nets.push(WifiNet { saved: saved.iter().any(|s| s.1 == ssid), ssid, signal, secure, connected: false }),
        }
    }
    nets.sort_by(|a, b| b.saved.cmp(&a.saved).then(b.signal.cmp(&a.signal)));
    update(st, |g| {
        g.nets = nets;
        g.scanning = false;
    });
    wifi_status(st);
}

fn wifi_connect(st: &Arc<Mutex<State>>, ssid: &str, psk: Option<String>) {
    let saved = saved_networks();
    let (id, fresh) = match saved.iter().find(|s| s.1 == ssid) {
        Some(s) if psk.is_none() => (s.0.clone(), false),
        found => {
            if let Some(s) = found {
                let _ = wpa(&["remove_network", &s.0]);
            }
            let id = wpa(&["add_network"]).unwrap_or_default().lines().last().unwrap_or("").trim().to_string();
            if id.parse::<i32>().is_err() {
                update(st, |g| {
                    g.connecting = None;
                    g.msg = Some(crate::t!("wifi.failed").into());
                });
                return;
            }
            let r = wpa(&["set_network", &id, "ssid", &hex(ssid)]).unwrap_or_default();
            let _ = wpa(&["set_network", &id, "scan_ssid", "1"]);
            net_log(&format!("connect: new network {id}, ssid: {}", r.trim()));
            match &psk {
                Some(p) => {
                    let r = wpa(&["set_network", &id, "psk", &format!("\"{p}\"")]).unwrap_or_default();
                    net_log(&format!("connect: psk ({} chars): {}", p.chars().count(), r.trim()));
                    // WPA2 and WPA3 routers both (if this wpa_supplicant knows SAE)
                    let r = wpa(&["set_network", &id, "key_mgmt", "WPA-PSK SAE"]).unwrap_or_default();
                    if !r.contains("OK") {
                        let _ = wpa(&["set_network", &id, "key_mgmt", "WPA-PSK"]);
                    } else {
                        let _ = wpa(&["set_network", &id, "ieee80211w", "1"]);
                    }
                    net_log(&format!("connect: key_mgmt WPA-PSK SAE: {}", r.trim()));
                }
                None => {
                    let _ = wpa(&["set_network", &id, "key_mgmt", "NONE"]);
                }
            }
            (id, true)
        }
    };
    let _ = wpa(&["enable_network", &id]);
    let _ = wpa(&["select_network", &id]);
    // select_network disables the others: enable them again for auto-join
    for s in &saved {
        if s.0 != id {
            let _ = wpa(&["enable_network", &s.0]);
        }
    }
    let t = Instant::now();
    let mut ok = false;
    let mut last = String::new();
    while t.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(700));
        let s = wpa(&["status"]).unwrap_or_default();
        let state = s.lines().find(|l| l.starts_with("wpa_state=")).unwrap_or("wpa_state=?").to_string();
        if state != last {
            net_log(&format!("connect: {:.1}s {state}", t.elapsed().as_secs_f32()));
            last = state;
        }
        if s.contains("wpa_state=COMPLETED") {
            ok = true;
            break;
        }
    }
    net_log(&format!("connect: {} saved={} fresh={fresh}", if ok { "ok" } else { "failed" }, !saved.is_empty()));
    if ok {
        let r = wpa(&["save_config"]).unwrap_or_default();
        net_log(&format!("connect: save_config: {}", r.trim()));
    } else if fresh {
        let _ = wpa(&["remove_network", &id]);
    }
    update(st, |g| {
        g.connecting = None;
        g.msg = Some(if ok { crate::t!("wifi.connected_to", ssid) } else { crate::t!("wifi.failed").to_string() });
        if ok {
            for n in g.nets.iter_mut() {
                if n.ssid == ssid {
                    n.saved = true;
                }
            }
        }
    });
    wifi_status(st);
}

fn bt_devices() -> Vec<BtDev> {
    let mut v: Vec<BtDev> = Vec::new();
    for l in run("bluetoothctl", &["devices"]).unwrap_or_default().lines() {
        let mut it = l.splitn(3, ' ');
        if it.next() != Some("Device") {
            continue;
        }
        let (Some(mac), Some(name)) = (it.next(), it.next()) else { continue };
        if v.len() >= 16 {
            break;
        }
        let info = run("bluetoothctl", &["info", mac]).unwrap_or_default();
        let has = |k: &str| info.lines().any(|l| l.trim() == k);
        let icon = info.lines().find_map(|l| l.trim().strip_prefix("Icon: ")).unwrap_or("").to_string();
        // nameless devices show their address as name: skip them
        if name.replace('-', ":") == mac {
            continue;
        }
        v.push(BtDev { mac: mac.into(), name: name.into(), paired: has("Paired: yes"), connected: has("Connected: yes"), icon });
    }
    v.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.paired.cmp(&a.paired)).then(a.name.cmp(&b.name)));
    v
}

/// Route ALSA's default output to a connected Bluetooth headset (or back).
fn bt_audio_route(devs: &[BtDev]) {
    // games run with HOME=.leafyui/home (run_port.sh)
    let p = paths().sys.join("home/.asoundrc");
    match devs.iter().find(|d| d.connected && d.is_audio()) {
        Some(d) => {
            let cfg = format!("defaults.bluealsa.device \"{}\"\ndefaults.bluealsa.profile \"a2dp\"\npcm.!default {{\n  type plug\n  slave.pcm \"bluealsa\"\n}}\nctl.!default {{\n  type bluealsa\n}}\n", d.mac);
            crate::util::write_str(&p, &cfg);
        }
        None => {
            if std::fs::read_to_string(&p).is_ok_and(|s| s.contains("bluealsa")) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

fn bt_refresh(st: &Arc<Mutex<State>>) {
    let devs = bt_devices();
    bt_audio_route(&devs);
    update(st, |g| g.bt_devs = devs);
}

fn stop_scanner(c: &mut Option<std::process::Child>) {
    if let Some(mut ch) = c.take() {
        if let Some(i) = ch.stdin.as_mut() {
            use std::io::Write;
            let _ = i.write_all(b"scan off\nquit\n");
        }
        drop(ch.stdin.take());
        for _ in 0..20 {
            if ch.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = ch.kill();
        let _ = ch.wait();
    }
}

fn worker(st: Arc<Mutex<State>>, rx: Receiver<Cmd>, host: bool) {
    if host {
        return fake_worker(st, rx);
    }
    let mut bt_scan_until: Option<Instant> = None;
    // discovery runs in an interactive bluetoothctl (older BlueZ has no --timeout)
    let mut bt_scanner: Option<std::process::Child> = None;
    loop {
        let cmd = match rx.recv_timeout(Duration::from_millis(if bt_scan_until.is_some() { 2000 } else { 60_000 })) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Some(until) = bt_scan_until {
            bt_refresh(&st);
            if Instant::now() > until {
                bt_scan_until = None;
                stop_scanner(&mut bt_scanner);
                update(&st, |g| g.bt_scanning = false);
                nlog!("bt: {} devices", st.lock().unwrap().bt_devs.len());
            }
        }
        let Some(cmd) = cmd else { continue };
        match cmd {
            Cmd::Quit => {
                stop_scanner(&mut bt_scanner);
                return;
            }
            Cmd::WifiOn(on) => {
                script("wifi.sh", if on { "on" } else { "off" });
                update(&st, |g| {
                    g.wifi_on = on;
                    if !on {
                        g.ssid = None;
                        g.nets.clear();
                    }
                });
                if on {
                    std::thread::sleep(Duration::from_millis(1500));
                    wifi_scan(&st);
                }
            }
            Cmd::WifiScan => wifi_scan(&st),
            Cmd::WifiStatus => wifi_status(&st),
            Cmd::WifiConnect(ssid, psk) => wifi_connect(&st, &ssid, psk),
            Cmd::WifiForget(ssid) => {
                for s in saved_networks() {
                    if s.1 == ssid {
                        let _ = wpa(&["remove_network", &s.0]);
                    }
                }
                let _ = wpa(&["save_config"]);
                update(&st, |g| {
                    for n in g.nets.iter_mut() {
                        if n.ssid == ssid {
                            n.saved = false;
                        }
                    }
                });
                wifi_status(&st);
            }
            Cmd::BtOn(on) => {
                script("bt.sh", if on { "on" } else { "off" });
                update(&st, |g| {
                    g.bt_on = on;
                    if !on {
                        g.bt_devs.clear();
                    }
                });
                if on {
                    bt_refresh(&st);
                } else {
                    bt_audio_route(&[]);
                }
            }
            Cmd::BtScan => {
                stop_scanner(&mut bt_scanner);
                // unblocked, powered, then an interactive bluetoothctl keeps discovery on;
                // it needs a moment to reach bluetoothd before it takes commands
                script("bt.sh", "scan");
                let out = std::fs::OpenOptions::new().create(true).append(true).open(paths().sys.join("logs/net.log")).map(Stdio::from).unwrap_or(Stdio::null());
                match Command::new(tool("bluetoothctl")).stdin(Stdio::piped()).stdout(out).stderr(Stdio::null()).spawn() {
                    Ok(mut c) => {
                        use std::io::Write;
                        std::thread::sleep(Duration::from_millis(800));
                        if let Some(i) = c.stdin.as_mut() {
                            let _ = i.write_all(b"power on\n");
                            let _ = i.flush();
                        }
                        std::thread::sleep(Duration::from_millis(500));
                        if let Some(i) = c.stdin.as_mut() {
                            let _ = i.write_all(b"scan on\n");
                            let _ = i.flush();
                        }
                        bt_scanner = Some(c);
                        std::thread::sleep(Duration::from_millis(1500));
                        let show = run("bluetoothctl", &["show"]).unwrap_or_default();
                        let disc = show.lines().any(|l| l.trim() == "Discovering: yes");
                        nlog!("bt: discovering {disc}");
                        if !disc {
                            // some BlueZ builds want the plain command too
                            let _ = run("bluetoothctl", &["scan", "on"]);
                        }
                    }
                    Err(e) => nlog!("bt: bluetoothctl: {e}"),
                }
                bt_scan_until = Some(Instant::now() + Duration::from_secs(20));
                update(&st, |g| g.bt_scanning = true);
            }
            Cmd::BtRefresh => bt_refresh(&st),
            Cmd::BtPair(mac) => {
                let _ = run("bluetoothctl", &["trust", &mac]);
                let ok = run("bluetoothctl", &["pair", &mac]).is_some_and(|o| o.contains("successful") || o.contains("AlreadyExists"));
                let ok = ok && run("bluetoothctl", &["connect", &mac]).is_some_and(|o| o.contains("successful"));
                update(&st, |g| {
                    g.bt_busy = None;
                    if !ok {
                        g.msg = Some(crate::t!("bt.failed").into());
                    }
                });
                bt_refresh(&st);
            }
            Cmd::BtConnect(mac) => {
                let ok = run("bluetoothctl", &["connect", &mac]).is_some_and(|o| o.contains("successful"));
                update(&st, |g| {
                    g.bt_busy = None;
                    if !ok {
                        g.msg = Some(crate::t!("bt.failed").into());
                    }
                });
                bt_refresh(&st);
            }
            Cmd::BtDisconnect(mac) => {
                let _ = run("bluetoothctl", &["disconnect", &mac]);
                update(&st, |g| g.bt_busy = None);
                bt_refresh(&st);
            }
            Cmd::BtRemove(mac) => {
                let _ = run("bluetoothctl", &["remove", &mac]);
                bt_refresh(&st);
            }
        }
    }
}

/// Host: a believable little world for screenshots and UI tests.
fn fake_worker(st: Arc<Mutex<State>>, rx: Receiver<Cmd>) {
    let nets = || {
        vec![
            WifiNet { ssid: "Dom".into(), signal: -48, secure: true, saved: true, connected: true },
            WifiNet { ssid: "Pokój gier 5G".into(), signal: -61, secure: true, saved: false, connected: false },
            WifiNet { ssid: "Kawiarnia Liść".into(), signal: -72, secure: false, saved: false, connected: false },
            WifiNet { ssid: "UPC2481337".into(), signal: -83, secure: true, saved: false, connected: false },
        ]
    };
    let devs = || {
        vec![
            BtDev { mac: "AA:00:00:00:00:01".into(), name: "Pixel Buds Pro".into(), paired: true, connected: false, icon: "audio-headset".into() },
            BtDev { mac: "AA:00:00:00:00:02".into(), name: "8BitDo Micro".into(), paired: false, connected: false, icon: "input-gaming".into() },
        ]
    };
    update(&st, |g| {
        if g.wifi_on {
            g.nets = nets();
            g.ssid = Some("Dom".into());
            g.signal = -48;
            g.ip = Some("192.168.1.42".into());
        }
        if g.bt_on {
            g.bt_devs = devs();
        }
    });
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Quit => return,
            Cmd::WifiOn(on) => update(&st, |g| {
                g.wifi_on = on;
                g.nets = if on { nets() } else { vec![] };
                g.ssid = on.then(|| "Dom".into());
            }),
            Cmd::WifiConnect(ssid, _) => {
                std::thread::sleep(Duration::from_millis(600));
                update(&st, |g| {
                    g.connecting = None;
                    g.ssid = Some(ssid.clone());
                    for n in g.nets.iter_mut() {
                        n.connected = n.ssid == ssid;
                        n.saved |= n.connected;
                    }
                    g.msg = Some(crate::t!("wifi.connected_to", ssid));
                });
            }
            Cmd::BtOn(on) => update(&st, |g| {
                g.bt_on = on;
                g.bt_devs = if on { devs() } else { vec![] };
            }),
            Cmd::BtPair(mac) | Cmd::BtConnect(mac) => update(&st, |g| {
                g.bt_busy = None;
                for d in g.bt_devs.iter_mut() {
                    if d.mac == mac {
                        d.paired = true;
                        d.connected = true;
                    }
                }
            }),
            Cmd::BtDisconnect(mac) => update(&st, |g| {
                g.bt_busy = None;
                for d in g.bt_devs.iter_mut() {
                    if d.mac == mac {
                        d.connected = false;
                    }
                }
            }),
            _ => update(&st, |_| {}),
        }
    }
}
