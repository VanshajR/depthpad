//! Corsair K70 PRO TKL (1B1C:2B14) and VANGUARD PRO 96 (1B1C:2B0E), from HallJoy's `k70_session.rs`,
//! `vanguard_session.rs` and `corsair.rs`. Read-only: every request reads a property or a file.
//!
//! K70: 256-byte reports 08 02 <property> 00 <sub>, answered by 00 02 00 and data. Vanguard:
//! 1024-byte reports 00 01 <session> <command>, inside a session opened with a token the keyboard
//! echoes. Both check the USB IDs, the exact firmware and the region, read each key's rest and
//! bottom-out sensor values (property C6), then poll all sensors at once (property C7). The
//! sensors aren't linear, so a curve per key type turns readings into travel.

use super::catalogs::{K70, K70_CURVES, VANGUARD, VANGUARD_CURVES};
use super::{le16, Waiting};
use crate::protocols::analog::{AnalogProtocol, Keys, Out};

pub struct K70Layout {
    pub region: u32,
    pub keys: &'static [u16],
    pub curves: &'static [u16],
}

pub struct VanguardLayout {
    pub id: u8,
    pub count: usize,
    pub keys: [u16; 100],
    /// Sensor of each key usage.
    pub sensors: [u8; 139],
    pub factory: [u8; 100],
    /// Curve by switch type and key usage - 4.
    pub overrides: [[u8; 135]; 6],
}

const ATTEMPTS: u32 = 3;
const REPLY_SECS: f64 = 0.25;
const K70_LEN: usize = 256;
const VANGUARD_LEN: usize = 1024;

/// Depth 0..1 of a sensor `delta` away from rest: 40 steps, interpolated.
fn depth(delta: u16, scale: u16, divisor: u32, curve: &[u16; 41]) -> f64 {
    let at = |step: usize| curve[step] as u32 * scale as u32 / divisor;
    let raw = delta as u32;
    if scale == 0 || raw <= at(1) {
        return 0.0;
    }
    for step in (1..40).rev() {
        let low = at(step);
        if raw > low {
            let span = at(step + 1).saturating_sub(low);
            let part = if span == 0 { 1.0 } else { ((raw - low) as f64 / span as f64).min(1.0) };
            return (step as f64 + part) / 40.0;
        }
    }
    1.0
}

fn region_name(model: &str, region: u32) -> Option<String> {
    let suffix = match region { 1 => "ANSI", 2 => "ISO", 4 => "JIS", _ => return None };
    Some(format!("{model}-{suffix}"))
}

// ---------------------------------------------------------------------------------------- K70

const K70_FIRMWARE: u32 = 0x0036_0C01;
/// The setup requests (property, sub), then the live one.
const K70_STEPS: [(u8, u8); 8] = [(0x11, 0), (0x12, 0), (0x13, 0), (0x41, 0), (0xC6, 3), (0xC6, 2), (0xC6, 3), (0xC7, 0)];
const K70_LIVE: usize = 7;

#[derive(Default)]
pub struct K70Tkl {
    step: usize,
    wait: Waiting,
    attempts: u32,
    layout: Option<&'static K70Layout>,
    rest: Vec<u16>,
    scale: Vec<u16>,
    reason: Option<&'static str>,
}

impl K70Tkl {
    fn ask(&mut self, step: usize) -> Vec<Out> {
        self.step = step;
        self.wait.restart();
        let (property, sub) = K70_STEPS[step];
        vec![Out::write(0, K70_LEN, &[0x08, 0x02, property, 0, sub])]
    }

    fn fail(&mut self, why: &'static str) -> Vec<Out> {
        self.reason = Some(why);
        Vec::new()
    }

    /// One value per sensor; None when anything follows them.
    fn words(&self, d: &[u8]) -> Option<Vec<u16>> {
        let n = self.layout?.keys.len();
        (d.len() >= 3 + 2 * n && d[3 + 2 * n..].iter().all(|&b| b == 0)).then(|| (0..n).map(|i| le16(d, 3 + 2 * i)).collect())
    }
}

impl AnalogProtocol for K70Tkl {
    fn start(&mut self) -> Vec<Out> {
        self.attempts += 1;
        if self.reason.is_some() {
            return Vec::new();
        }
        if self.attempts > ATTEMPTS {
            return self.fail("the keyboard didn't complete analog setup. Close iCUE and try again");
        }
        self.ask(0)
    }

    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        if self.reason.is_some() || d.len() < K70_LEN || d[..3] != [0, 2, 0] {
            return (None, Vec::new());
        }
        let value = u32::from_le_bytes([d[3], d[4], d[5], d[6]]);
        match self.step {
            0 if value != 0x1B1C => return (None, self.start()),
            1 if value != 0x2B14 => return (None, self.start()),
            2 if value != K70_FIRMWARE => return (None, self.fail("its firmware isn't the version Depthpad was written for")),
            3 => {
                self.layout = K70.iter().find(|l| l.region == value);
                if self.layout.is_none() {
                    return (None, self.fail("the keyboard has a layout Depthpad doesn't know"));
                }
            }
            4..=6 => {
                let (Some(words), Some(layout)) = (self.words(d), self.layout) else { return (None, self.start()) };
                match self.step {
                    4 => self.rest = words,
                    5 => {
                        self.scale = words.iter().zip(&self.rest).map(|(b, r)| b.saturating_sub(*r) / 500).collect();
                        let bad = |i: usize| self.rest[i] == 0 || words[i] >= 0x4000 || self.scale[i] == 0;
                        if layout.keys.iter().enumerate().any(|(i, &k)| k != 0 && bad(i)) {
                            return (None, self.fail("the keyboard's calibration looks wrong"));
                        }
                    }
                    _ if words != self.rest => return (None, self.start()),
                    _ => {}
                }
            }
            K70_LIVE => {
                let (Some(words), Some(layout)) = (self.words(d), self.layout) else { return (None, self.start()) };
                let mut keys = Keys::new();
                for (i, &key) in layout.keys.iter().enumerate().filter(|(_, &k)| k != 0) {
                    if words[i] == 0 || words[i] >= 0x4000 {
                        return (None, self.start());
                    }
                    let v = depth(words[i].saturating_sub(self.rest[i]), self.scale[i], 1, &K70_CURVES[layout.curves[i] as usize]);
                    if v > 0.0 {
                        keys.insert(key, v);
                    }
                }
                self.attempts = 0;
                return (Some(keys), self.ask(K70_LIVE));
            }
            _ => {}
        }
        (None, self.ask(self.step + 1))
    }

    fn tick(&mut self, now: f64) -> Vec<Out> {
        if self.reason.is_none() && self.wait.over(now, REPLY_SECS) { self.start() } else { Vec::new() }
    }

    fn identity(&self) -> Option<String> {
        region_name("K70PROTKL-1B1C-2B14", self.layout?.region)
    }

    fn problem(&self) -> Option<String> {
        self.reason.map(str::to_string)
    }
}

// ----------------------------------------------------------------------------------- Vanguard

const VANGUARD_FIRMWARE: u32 = 0x00AB_0802;
const BRAGI: u16 = 0x0501;
const SESSION: u8 = 27;
const PROPERTY: u8 = 2;
const OPEN_FILE: u8 = 13;
const FILE_SIZE: u8 = 9;
const READ_FILE: u8 = 8;
const CLOSE_FILE: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Open,
    Info(u16),
    /// Reading a file: the directory (false) or the switch list (true).
    FileOpen(bool),
    FileSize(bool),
    FileRead(bool),
    DirectoryClose,
    Rest,
    Bottom,
    RestAgain,
    Close,
    Live,
}

pub struct Vanguard {
    step: Step,
    wait: Waiting,
    attempts: u32,
    token: u32,
    session: u8,
    /// Setup is done: the next session is for reading sensors.
    ready: bool,
    layout: Option<&'static VanguardLayout>,
    file: Vec<u8>,
    size: usize,
    directory: Option<Vec<u8>>,
    saved: bool,
    switches: bool,
    rest: Vec<u16>,
    scale: Vec<u16>,
    curves: [u8; 100],
    reason: Option<&'static str>,
}

/// The file IDs in the directory: whether the keyboard has its own calibration and switch list.
fn parse_directory(d: &[u8]) -> Option<(bool, bool)> {
    if d.len() < 4 || le16(d, 0) != 0xAB5B || 4 + le16(d, 2) as usize * 2 != d.len() {
        return None;
    }
    let ids: Vec<u16> = d[4..].chunks_exact(2).map(|b| le16(b, 0)).collect();
    Some((ids.contains(&0xCA), ids.contains(&0x4B)))
}

impl Vanguard {
    /// `token` names our session; any value other programs wouldn't pick.
    pub fn new(token: u32) -> Self {
        Self {
            step: Step::Open, wait: Waiting::default(), attempts: 0, token, session: 0, ready: false, layout: None, file: Vec::new(),
            size: 0, directory: None, saved: false, switches: false, rest: Vec::new(), scale: Vec::new(), curves: [0; 100], reason: None,
        }
    }

    fn request(&self, command: u8, data: &[u8]) -> Out {
        let mut head = vec![0, 1, self.session, command];
        head.extend_from_slice(data);
        Out::write(0, VANGUARD_LEN, &head)
    }

    fn close_session(&mut self) -> Option<Out> {
        if self.session == 0 {
            return None;
        }
        let mut data = vec![2];
        data.extend(self.token.to_le_bytes());
        data.push(self.session);
        let o = self.request(SESSION, &data);
        self.session = 0;
        Some(o)
    }

    fn ask(&mut self, step: Step) -> Vec<Out> {
        self.step = step;
        self.wait.restart();
        let property = |p: u16, sub: u8| [p as u8, (p >> 8) as u8, sub];
        let o = match step {
            Step::Open => {
                let mut data = vec![1];
                data.extend(self.token.to_le_bytes());
                self.request(SESSION, &data)
            }
            Step::Info(p) => self.request(PROPERTY, &property(p, 0)),
            Step::FileOpen(switches) => self.request(OPEN_FILE, &[switches as u8, if switches { 0x4B } else { 0x11 }, 0]),
            Step::FileSize(switches) => self.request(FILE_SIZE, &[switches as u8]),
            Step::FileRead(switches) => self.request(READ_FILE, &[switches as u8]),
            Step::DirectoryClose => self.request(CLOSE_FILE, &[1, 0]),
            Step::Rest | Step::RestAgain => self.request(PROPERTY, &property(0xC6, if self.saved { 6 } else { 3 })),
            Step::Bottom => self.request(PROPERTY, &property(0xC6, if self.saved { 5 } else { 2 })),
            Step::Close => self.close_session().unwrap_or_else(|| self.request(SESSION, &[2])),
            Step::Live => self.request(PROPERTY, &property(0xC7, 0)),
        };
        vec![o]
    }

    fn fail(&mut self, why: &'static str) -> Vec<Out> {
        self.reason = Some(why);
        self.close_session().into_iter().collect()
    }

    /// The sensors' rest and bottom-out values (both from the keyboard) make each key's scale.
    fn set_bottom(&mut self, mut bottom: Vec<u16>) -> bool {
        let Some(layout) = self.layout else { return false };
        if !self.saved {
            bottom[6] = bottom[6].saturating_sub(200); // as the factory values need
        }
        self.scale = self.rest.iter().zip(&bottom).map(|(r, b)| r.saturating_sub(*b) / 100).collect();
        self.curves = layout.factory;
        (0..layout.count).all(|i| layout.keys[i] == 0 || (self.scale[i] > 0 && self.rest[i] < 0x3FFF && bottom[i] != 0))
    }

    /// The switch types the keyboard was told about pick other curves.
    fn set_switches(&mut self) -> bool {
        let (f, Some(layout)) = (&self.file, self.layout) else { return false };
        if f.len() < 3 || le16(f, 0) != 0x67 || f[2] > 139 || 3 + f[2] as usize * 4 != f.len() {
            return false;
        }
        for r in f[3..].chunks_exact(4) {
            let (usage, ty) = (r[0] as usize, r[1] as usize);
            if !(4..139).contains(&usage) || ty >= 6 {
                return false;
            }
            let sensor = layout.sensors[usage] as usize;
            if sensor < layout.count {
                self.curves[sensor] = layout.overrides[ty][usage - 4];
            }
        }
        (0..layout.count).all(|i| layout.keys[i] == 0 || (self.curves[i] as usize) < VANGUARD_CURVES.len())
    }

    fn info(&mut self, property: u16, d: &[u8]) -> Vec<Out> {
        let next = match property {
            0x11 if le16(d, 5) == 0x1B1C => 0x12,
            0x12 if le16(d, 5) == 0x2B0E => 0x13,
            0x13 if u32::from_le_bytes([d[5], d[6], d[7], d[8]]) == VANGUARD_FIRMWARE => 0x105,
            0x13 => return self.fail("its firmware isn't the version Depthpad was written for"),
            0x105 if le16(d, 5) == BRAGI => 0x41,
            0x41 => {
                self.layout = VANGUARD.iter().find(|l| l.id == d[5]);
                return if self.layout.is_some() {
                    self.ask(Step::FileOpen(false))
                } else {
                    self.fail("the keyboard has a layout Depthpad doesn't know")
                };
            }
            _ => return self.fail("the keyboard isn't the one Depthpad expected"),
        };
        self.ask(Step::Info(next))
    }
}

impl AnalogProtocol for Vanguard {
    fn start(&mut self) -> Vec<Out> {
        if self.reason.is_some() {
            return Vec::new();
        }
        self.attempts += 1;
        let mut outs: Vec<Out> = self.close_session().into_iter().collect();
        if self.attempts > ATTEMPTS {
            self.reason = Some("the keyboard didn't complete analog setup. Close iCUE and try again");
            return outs;
        }
        self.token = self.token.wrapping_add(1);
        (self.ready, self.directory) = (false, None);
        outs.extend(self.ask(Step::Open));
        outs
    }

    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        if self.reason.is_some() || d.len() < VANGUARD_LEN || d[0] != 0 {
            return (None, Vec::new());
        }
        let calibration = matches!(self.step, Step::Rest | Step::Bottom | Step::RestAgain);
        let command = match self.step {
            Step::Open | Step::Close => SESSION,
            Step::FileOpen(_) => OPEN_FILE,
            Step::FileSize(_) => FILE_SIZE,
            Step::FileRead(_) => READ_FILE,
            Step::DirectoryClose => CLOSE_FILE,
            _ => PROPERTY,
        };
        // calibration replies have data where others repeat the command
        if !calibration && d[3] != command {
            return (None, Vec::new());
        }
        let echo = u32::from_le_bytes([d[5], d[6], d[7], d[8]]) == self.token;
        match self.step {
            Step::Open => {
                if d[2] != 0 || !echo {
                    return (None, Vec::new()); // the close reply of an earlier session
                }
                if d[1] != 0 || d[4] != 0 || !(1..=254).contains(&d[9]) {
                    return (None, self.start());
                }
                self.session = d[9];
                return (None, self.ask(if self.ready { Step::Live } else { Step::Info(0x11) }));
            }
            Step::Close => {
                if !echo {
                    return (None, Vec::new());
                }
                self.token ^= 0x79B9_F531;
                return (None, self.ask(Step::Open));
            }
            _ if d[2] != self.session => return (None, Vec::new()),
            _ if d[1] != 0 || (!calibration && d[4] != 0) => return (None, self.start()),
            _ => {}
        }
        let count = self.layout.map_or(0, |l| l.count);
        let outs = match self.step {
            Step::Info(p) => self.info(p, d),
            Step::FileOpen(s) => self.ask(Step::FileSize(s)),
            Step::FileSize(s) => {
                self.size = u32::from_le_bytes([d[7], d[8], d[9], d[10]]) as usize;
                self.file.clear();
                if !(1..=if s { 3 + 139 * 4 } else { 8004 }).contains(&self.size) {
                    return (None, self.start());
                }
                self.ask(Step::FileRead(s))
            }
            Step::FileRead(s) => {
                let n = (self.size - self.file.len()).min(VANGUARD_LEN - 5);
                self.file.extend_from_slice(&d[5..5 + n]);
                if self.file.len() < self.size {
                    self.ask(Step::FileRead(s))
                } else if !s {
                    self.ask(Step::DirectoryClose)
                } else if self.set_switches() {
                    // this file only closes with the session: closing it reloads settings
                    self.ask(Step::FileOpen(false))
                } else {
                    self.fail("the keyboard's switch list isn't one Depthpad knows")
                }
            }
            Step::DirectoryClose => match (&self.directory, parse_directory(&self.file)) {
                (None, Some((saved, switches))) => {
                    (self.saved, self.switches) = (saved, switches);
                    self.directory = Some(self.file.clone());
                    self.ask(Step::Rest)
                }
                // nothing changed while we were reading: a fresh session for the sensors
                (Some(before), _) if *before == self.file => {
                    self.ready = true;
                    self.ask(Step::Close)
                }
                _ => self.start(),
            },
            Step::Rest | Step::Bottom | Step::RestAgain => {
                let words: Vec<u16> = (0..count).map(|i| le16(d, 3 + 2 * i)).collect();
                if d[3 + 2 * count..].iter().any(|&b| b != 0) || words.iter().any(|&w| w > 0x3FFF) {
                    return (None, self.start());
                }
                match self.step {
                    Step::Rest => {
                        self.rest = words;
                        self.ask(Step::Bottom)
                    }
                    Step::Bottom => {
                        if self.set_bottom(words) {
                            self.ask(Step::RestAgain)
                        } else {
                            self.fail("the keyboard's calibration looks wrong")
                        }
                    }
                    _ if words != self.rest => self.start(),
                    _ => self.ask(Step::FileOpen(self.switches)),
                }
            }
            Step::Live => {
                let Some(layout) = self.layout else { return (None, self.start()) };
                let mut keys = Keys::new();
                for (i, &key) in layout.keys[..count].iter().enumerate().filter(|(_, &k)| k != 0) {
                    let raw = le16(d, 5 + 2 * i);
                    if raw == 0 || raw >= 0x3FFF {
                        return (None, self.start());
                    }
                    let v = depth(self.rest[i].saturating_sub(raw), self.scale[i], 10, &VANGUARD_CURVES[self.curves[i] as usize]);
                    if v > 0.0 {
                        keys.insert(key, v);
                    }
                }
                self.attempts = 0;
                return (Some(keys), self.ask(Step::Live));
            }
            Step::Open | Step::Close => Vec::new(),
        };
        (None, outs)
    }

    fn tick(&mut self, now: f64) -> Vec<Out> {
        if self.reason.is_none() && self.wait.over(now, REPLY_SECS) { self.start() } else { Vec::new() }
    }

    fn identity(&self) -> Option<String> {
        region_name("VANGUARDPRO96-1B1C-2B0E", self.layout?.id as u32)
    }

    fn problem(&self) -> Option<String> {
        self.reason.map(str::to_string)
    }

    fn stop(&mut self) -> Vec<Out> {
        self.close_session().into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn k70_checks_the_firmware_and_reads_all_keys_at_once() {
        let mut p = K70Tkl::default();
        let n = K70[0].keys.len();
        let a = K70[0].keys.iter().position(|&k| k == 4).unwrap();
        let reply = |property: u8, sub: u8, firmware: u32, pressed: bool| {
            let mut d = vec![0u8; K70_LEN];
            d[1] = 2;
            let value: u32 = match property { 0x11 => 0x1B1C, 0x12 => 0x2B14, 0x13 => firmware, _ => 1 };
            d[3..7].copy_from_slice(&value.to_le_bytes());
            if property >= 0xC6 {
                for i in 0..n {
                    let v: u16 = if sub == 2 || (pressed && i == a) { 7000 } else { 2000 };
                    d[3 + 2 * i..5 + 2 * i].copy_from_slice(&v.to_le_bytes());
                }
            }
            d
        };
        let mut o = p.start();
        for _ in 0..7 {
            let q = o[0].data.clone();
            o = p.input(0, &reply(q[2], q[4], K70_FIRMWARE, false)).1;
        }
        assert_eq!(o[0].data[2], 0xC7);
        assert_eq!(p.identity().as_deref(), Some("K70PROTKL-1B1C-2B14-ANSI"));
        let (keys, _) = p.input(0, &reply(0xC7, 0, 0, true));
        assert_eq!(keys.unwrap(), Keys::from([(4, 1.0)]));
        let (keys, _) = p.input(0, &reply(0xC7, 0, 0, false));
        assert!(keys.unwrap().is_empty());

        let mut p = K70Tkl::default();
        let mut o = p.start();
        for _ in 0..3 {
            let q = o[0].data.clone();
            o = p.input(0, &reply(q[2], q[4], 1, false)).1;
        }
        assert!(o.is_empty() && p.problem().is_some());
    }

    /// A Vanguard that answers like HallJoy's fixture.
    fn answer(q: &[u8], sizes: &mut usize, pressed: bool) -> Vec<u8> {
        let l = &VANGUARD[0];
        let mut d = vec![0u8; VANGUARD_LEN];
        (d[2], d[3]) = (q[2], q[3]);
        let directory = [0x5B, 0xAB, 1, 0, 0x4B, 0];
        let switches = [0x67, 0, 1, 4, 0, 20, 0];
        match q[3] {
            SESSION => {
                d[5..9].copy_from_slice(&q[5..9]);
                d[9] = if q[4] == 1 { 7 } else { q[9] };
            }
            FILE_SIZE => {
                *sizes = if q[4] == 1 { switches.len() } else { directory.len() };
                d[7] = *sizes as u8;
            }
            READ_FILE if q[4] == 1 => d[5..12].copy_from_slice(&switches),
            READ_FILE => d[5..11].copy_from_slice(&directory),
            PROPERTY if q[4] == 0xC6 || q[4] == 0xC7 => {
                let at = if q[4] == 0xC6 { 3 } else { 5 };
                let a = l.keys.iter().position(|&k| k == 4).unwrap();
                for i in 0..l.count {
                    let v: u16 = if (q[4] == 0xC6 && q[6] == 2) || (pressed && i == a) { 2000 } else { 9000 };
                    d[at + 2 * i..at + 2 + 2 * i].copy_from_slice(&v.to_le_bytes());
                }
            }
            PROPERTY => {
                let v: u32 = match le16(q, 4) { 0x11 => 0x1B1C, 0x12 => 0x2B0E, 0x13 => VANGUARD_FIRMWARE, 0x105 => BRAGI as u32, _ => 1 };
                d[5..9].copy_from_slice(&v.to_le_bytes());
            }
            _ => {}
        }
        d
    }

    #[test]
    fn vanguard_sets_up_in_one_session_and_reads_in_another() {
        let mut p = Vanguard::new(1000);
        let mut o = p.start();
        let mut size = 0;
        let mut steps = 0;
        while p.step != Step::Live {
            assert_eq!(o.len(), 1);
            o = p.input(0, &answer(&o[0].data, &mut size, false)).1;
            assert!(p.problem().is_none(), "{:?}", p.problem());
            steps += 1;
            assert!(steps < 40);
        }
        let (keys, o) = p.input(0, &answer(&o[0].data, &mut size, true));
        assert_eq!(keys.unwrap(), Keys::from([(4, 1.0)]));
        let (keys, _) = p.input(0, &answer(&o[0].data, &mut size, false));
        assert!(keys.unwrap().is_empty());
        assert_eq!(p.identity().as_deref(), Some("VANGUARDPRO96-1B1C-2B0E-ANSI"));
        // the session is closed on the way out, once
        assert_eq!(p.stop()[0].data[2..5], [7, SESSION, 2]);
        assert!(p.stop().is_empty());
    }
}
