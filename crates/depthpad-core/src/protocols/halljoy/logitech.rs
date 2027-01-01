//! Logitech G PRO X2 RAPID (046D:C364) and G512 X 75 (046D:C35F) over USB, from HallJoy's
//! `logitech.rs`, `logitech_rapid_hid.rs` and `logitech_g512x.rs`.
//!
//! HID++ 2.0 long reports (ID 11, 19 bytes): device FF, feature index, function and software ID,
//! data. Feature 1B08 (found through the root feature) streams analog travel once its function 3
//! is set to 1; this is asked again every two seconds and set to 0 when done. Version 2 lists the
//! pressed keys in 0.01 mm, version 1 in 0.1 mm, five keys a report.
//!
//! The older G PRO X TKL RAPID (C35B) is left out, as in HallJoy: a firmware fault loses releases.

use super::catalogs::{G512X, RAPID};
use super::Waiting;
use crate::protocols::analog::{AnalogProtocol, Keys, Out};

const ID: u8 = 0x11;
const LEN: usize = 19;
const DEVICE: u8 = 0xFF;
const SOFTWARE: u8 = 0x0B;
const ATTEMPTS: u32 = 3;
const REPLY_SECS: f64 = 0.5;
const REARM_SECS: f64 = 2.0;
/// Reports outside the format before giving up (once they outnumber the good ones).
const BAD_REPORTS: u32 = 16;

fn travel(hi: u8, lo: u8) -> u16 {
    u16::from_be_bytes([hi, lo])
}

/// Travel from feature version 1. The keyboard sends one report per change, and up to five keys
/// fit in one. With more, the parts take turns: one change sends the first five keys, the next
/// the rest, so the second part can be more than a second late and every listed depth counts at
/// once. Released keys are left out without a zero, so only a finished list shows a release.
struct Live {
    depth: [u16; 256],
    listed: [bool; 256],
    /// In the second part when last listed.
    behind: [bool; 256],
    missed: [bool; 256],
    length: usize,
    open: bool,
}

impl Live {
    fn new() -> Self {
        Self { depth: [0; 256], listed: [false; 256], behind: [false; 256], missed: [false; 256], length: 0, open: false }
    }

    /// False for a report outside the format. `d` is the part after the report's header.
    fn feed(&mut self, d: &[u8], full: u16) -> bool {
        let keys = || d[1..16].chunks_exact(3).filter(|s| s[0] != 0xFF).map(|s| (s[0] as usize, travel(s[1], s[2])));
        if d[0] > 1 || keys().any(|(_, v)| v as u32 * 10 > full as u32 * 11) {
            self.open = false;
            return false;
        }
        let more = d[0] == 1;
        // a first part instead of the awaited second one starts a new list
        if more && keys().any(|(id, _)| self.listed[id]) {
            self.open = false;
        }
        let second = self.open;
        if !second {
            (self.listed, self.length) = ([false; 256], 0);
        }
        self.open = more;
        for (id, v) in keys() {
            self.depth[id] = v;
            self.length += (v != 0 && !self.listed[id]) as usize;
            (self.listed[id], self.behind[id], self.missed[id]) = (true, second, false);
        }
        if more {
            return true;
        }
        // The parts show two different moments: if a key of the first part is released in
        // between, the keys behind it move up, and one of them is in neither part while held.
        for id in 0..256 {
            if self.depth[id] == 0 || self.listed[id] {
                continue;
            }
            if second && self.behind[id] && !self.missed[id] {
                self.missed[id] = true;
            } else {
                self.depth[id] = 0;
            }
        }
        // The list's length still shows that a key is gone: the one closest to rest.
        while second && self.depth.iter().filter(|&&v| v != 0).count() > self.length {
            let Some(id) = (0..256).filter(|&id| self.depth[id] != 0).min_by_key(|&id| self.depth[id]) else { break };
            self.depth[id] = 0;
        }
        true
    }
}

/// Travel from feature version 2: lists of any length, the last part marked. A key has to be
/// missing from two lists in a row to count as released.
#[derive(Default)]
struct Lists {
    parts: Vec<(u8, u16)>,
    depth: std::collections::BTreeMap<u8, (u16, bool)>,
}

impl Lists {
    /// Whether the report finished a list, or None for one outside the format.
    fn feed(&mut self, d: &[u8], full: u16) -> Option<bool> {
        for s in d[1..16].chunks_exact(3) {
            let v = travel(s[1], s[2]);
            let bad = d[0] > 1 || self.parts.len() >= 128 || if s[0] == 0xFF { v != 0 } else { v as u32 * 10 > full as u32 * 11 };
            if bad {
                self.parts.clear();
                return None;
            }
            if s[0] != 0xFF {
                self.parts.push((s[0], v));
            }
        }
        if d[0] == 1 {
            return Some(false);
        }
        let parts = std::mem::take(&mut self.parts);
        self.depth.retain(|id, (_, missed)| parts.iter().any(|p| p.0 == *id) || !std::mem::replace(missed, true));
        for (id, v) in parts {
            self.depth.insert(id, (v, false));
        }
        Some(true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Feature,
    Info,
    Arm,
    Live,
}

pub struct Logitech {
    g512x: bool,
    map: &'static [u16; 256],
    step: Step,
    wait: Waiting,
    attempts: u32,
    index: u8,
    version: u8,
    full: u16,
    live: Live,
    lists: Lists,
    good: u32,
    bad: u32,
    armed_at: Option<f64>,
    iso: bool,
    reason: Option<&'static str>,
}

impl Logitech {
    pub fn new(product_id: u16) -> Self {
        let g512x = product_id == 0xC35F;
        Self {
            g512x, map: if g512x { &G512X } else { &RAPID }, step: Step::Feature, wait: Waiting::default(), attempts: 0, index: 0,
            version: 0, full: 0, live: Live::new(), lists: Lists::default(), good: 0, bad: 0, armed_at: None, iso: false, reason: None,
        }
    }

    fn call(&self, index: u8, function: u8, data: &[u8]) -> Out {
        let mut head = vec![DEVICE, index, function << 4 | SOFTWARE];
        head.extend_from_slice(data);
        Out::write(ID, LEN, &head)
    }

    fn ask(&mut self, step: Step) -> Vec<Out> {
        self.step = step;
        self.wait.restart();
        vec![match step {
            Step::Feature => self.call(0, 0, &[0x1B, 0x08]),
            Step::Info => self.call(self.index, 0, &[]),
            Step::Arm | Step::Live => self.call(self.index, 3, &[1]),
        }]
    }

    fn fail(&mut self, why: &'static str) -> Vec<Out> {
        self.reason = Some(why);
        Vec::new()
    }

    /// An analog report (`d` starts at the part flag).
    fn report(&mut self, d: &[u8]) -> Option<Keys> {
        let complete = if self.version == 1 { self.live.feed(d, self.full).then_some(true) } else { self.lists.feed(d, self.full) };
        match complete {
            None => {
                self.bad += 1;
                if self.bad > BAD_REPORTS && self.bad > self.good {
                    self.reason = Some("the keyboard's analog reports aren't in a format Depthpad knows");
                }
                return None;
            }
            Some(false) => return None,
            Some(true) => self.good += 1,
        }
        let depth: Vec<(u8, u16)> = if self.version == 1 {
            (0..=255u8).map(|id| (id, self.live.depth[id as usize])).filter(|k| k.1 != 0).collect()
        } else {
            self.lists.depth.iter().map(|(&id, &(v, _))| (id, v)).collect()
        };
        self.iso |= self.g512x && depth.iter().any(|&(id, v)| v != 0 && matches!(self.map[id as usize], 0x64 | 0x32));
        Some(depth.into_iter()
            .filter(|&(id, v)| v != 0 && self.map[id as usize] != 0)
            .map(|(id, v)| (self.map[id as usize], (v as f64 / self.full as f64).min(1.0)))
            .collect())
    }
}

impl AnalogProtocol for Logitech {
    fn start(&mut self) -> Vec<Out> {
        self.attempts += 1;
        if self.reason.is_none() && self.attempts > ATTEMPTS {
            self.reason = Some("the keyboard didn't answer analog requests");
        }
        if self.reason.is_some() {
            return Vec::new();
        }
        (self.live, self.lists, self.armed_at) = (Live::new(), Lists::default(), None);
        self.ask(Step::Feature)
    }

    fn input(&mut self, id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        if id != ID || d.len() < LEN || d[0] != DEVICE || self.reason.is_some() {
            return (None, Vec::new());
        }
        if matches!(self.step, Step::Arm | Step::Live) && d[1..3] == [self.index, 0] {
            return (self.report(&d[3..]), Vec::new());
        }
        let (index, function) = match self.step {
            Step::Feature => (0, 0),
            Step::Info => (self.index, 0),
            Step::Arm => (self.index, 3),
            Step::Live => return (None, Vec::new()), // the answer to a repeated request
        };
        let address = function << 4 | SOFTWARE;
        if d[1..4] == [0xFF, index, address] {
            return (None, self.fail("the keyboard refused an analog request"));
        }
        if d[1..3] != [index, address] {
            return (None, Vec::new());
        }
        let a = &d[3..];
        match self.step {
            Step::Feature => {
                (self.index, self.version) = (a[0], a[2]);
                if a[0] == 0 {
                    return (None, self.fail("its firmware has no analog output"));
                }
                if !matches!(self.version, 1 | 2) {
                    return (None, self.fail("its firmware isn't a version Depthpad was written for"));
                }
                (None, self.ask(Step::Info))
            }
            Step::Info => {
                self.full = travel(a[3], a[4]);
                if !(if self.version == 1 { 10..=80 } else { 300..=600 }).contains(&self.full) {
                    return (None, self.fail("the keyboard gave an implausible travel range"));
                }
                (None, self.ask(Step::Arm))
            }
            _ => {
                (self.step, self.attempts) = (Step::Live, 0);
                (Some(Keys::new()), Vec::new())
            }
        }
    }

    fn tick(&mut self, now: f64) -> Vec<Out> {
        if self.reason.is_some() {
            return Vec::new();
        }
        if self.step == Step::Live {
            if now - *self.armed_at.get_or_insert(now) < REARM_SECS {
                return Vec::new();
            }
            self.armed_at = Some(now);
            return self.ask(Step::Live);
        }
        if self.wait.over(now, REPLY_SECS) { self.start() } else { Vec::new() }
    }

    fn identity(&self) -> Option<String> {
        // both G512 X 75 layouts have the same USB ID: a key only the ISO one has tells them apart
        self.iso.then(|| "G512X75-046D-C35F-ISO".to_string())
    }

    fn problem(&self) -> Option<String> {
        self.reason.map(str::to_string)
    }

    fn event_driven(&self) -> bool {
        self.step == Step::Live
    }

    fn stop(&mut self) -> Vec<Out> {
        if matches!(self.step, Step::Arm | Step::Live) { vec![self.call(self.index, 3, &[0])] } else { Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(more: u8, keys: &[(u8, u16)]) -> Vec<u8> {
        let mut d = vec![0u8; 16];
        d[0] = more;
        for (i, s) in d[1..].chunks_exact_mut(3).enumerate() {
            let (id, v) = keys.get(i).copied().unwrap_or((0xFF, 0));
            s[0] = id;
            s[1..].copy_from_slice(&v.to_be_bytes());
        }
        d
    }

    /// D, A, two arrows, and the left arrow at `left` (HallJoy's G512 X 75 recording).
    fn six(left: u16) -> Vec<u8> {
        list(1, &[(0x1B, 40), (0x19, 40), (0x3F, 40), (0x3C, 40), (0x3D, left)])
    }

    fn device(version: u8, full: u16, pid: u16) -> Logitech {
        let mut p = Logitech::new(pid);
        assert_eq!(p.start()[0].data[..5], [0xFF, 0, 0x0B, 0x1B, 0x08]);
        let reply = |head: &[u8]| { let mut d = vec![0u8; LEN]; d[..head.len()].copy_from_slice(head); d };
        p.input(ID, &reply(&[0xFF, 0, 0x0B, 12, 0, version]));
        let [hi, lo] = full.to_be_bytes();
        let (_, o) = p.input(ID, &reply(&[0xFF, 12, 0x0B, 0, 0, 0, hi, lo]));
        assert_eq!(o[0].data[..4], [0xFF, 12, 0x3B, 1]);
        assert_eq!(p.input(ID, &reply(&[0xFF, 12, 0x3B, 1])), (Some(Keys::new()), Vec::new()));
        assert!(p.event_driven());
        p
    }

    fn send(p: &mut Logitech, part: Vec<u8>) -> Option<Keys> {
        let mut d = vec![0xFF, 12, 0];
        d.extend(part);
        p.input(ID, &d).0
    }

    #[test]
    fn g512x_keeps_keys_split_over_two_reports() {
        let mut p = device(1, 40, 0xC35F);
        send(&mut p, six(34));
        let keys = send(&mut p, list(0, &[(0x10, 40)])).unwrap();
        assert_eq!(keys.len(), 6);
        assert_eq!(keys[&0x1A], 1.0); // W
        // the left arrow is released between the parts: W moves up and is in neither
        send(&mut p, six(3));
        let keys = send(&mut p, list(0, &[])).unwrap();
        assert_eq!((keys.contains_key(&0x50), keys[&0x1A]), (false, 1.0));
        assert!(send(&mut p, list(0, &[])).unwrap().is_empty());
        assert_eq!(p.identity(), None);
        send(&mut p, list(0, &[(0x27, 20)]));
        assert!(p.identity().is_some());
        assert_eq!(p.stop()[0].data[..4], [0xFF, 12, 0x3B, 0]);
    }

    #[test]
    fn pro_x2_releases_a_key_missing_from_two_lists() {
        let mut p = device(2, 400, 0xC364);
        let a = RAPID.iter().position(|&h| h == 4).unwrap() as u8;
        assert_eq!(send(&mut p, list(0, &[(a, 200)])).unwrap(), Keys::from([(4, 0.5)]));
        assert_eq!(send(&mut p, list(0, &[])).unwrap(), Keys::from([(4, 0.5)]));
        assert!(send(&mut p, list(0, &[])).unwrap().is_empty());
        assert!(send(&mut p, list(0, &[(a, 999)])).is_none());
    }

    #[test]
    fn an_unknown_version_gets_nothing_more() {
        let mut p = Logitech::new(0xC364);
        p.start();
        let mut d = vec![0u8; LEN];
        d[..6].copy_from_slice(&[0xFF, 0, 0x0B, 12, 0, 0]);
        assert!(p.input(ID, &d).1.is_empty());
        assert!(p.problem().is_some());
    }
}
