//! Three boards that are only ever asked for readings, from HallJoy's `magcore87_hid.rs`,
//! `neo65_session.rs` and `boom68_hid.rs`:
//! - EPOMAKER Magcore 87 (369B:00B0): F4 03 00 <row> <column> FF reads one key, 0-255; the
//!   firmware clears the FF once it has read it.
//! - Neo65 Sonic HE+ (E560:EE65 ANSI, EF65 ISO): D0 AA reads each key's range, D0 A6 fourteen depths.
//! - LANGTU BOOM68-USB (0C45:80B5): AA 12 and AA 16 read its memory. The depth table is only used
//!   after checking that the firmware is the one HallJoy studied, by its whole code. Never send
//!   this board the other Sonix commands (device info, calibration).

use super::catalogs::{BOOM68, MAGCORE87, NEO65_ANSI, NEO65_ISO};
use super::{be16, le16, Waiting};
use crate::protocols::analog::{AnalogProtocol, Keys, Out};

const ATTEMPTS: u32 = 3;
const NO_ANSWER: &str = "the keyboard didn't answer analog requests";

// --------------------------------------------------------------------------------- Magcore 87

pub struct Magcore87 {
    slot: usize,
    sweep: usize,
    hot: bool,
    wait: Waiting,
    failures: u32,
    depth: [u8; 88],
    complete: bool,
    failed: bool,
}

impl Default for Magcore87 {
    fn default() -> Self {
        Self { slot: 0, sweep: 0, hot: false, wait: Waiting::default(), failures: 0, depth: [0; 88], complete: false, failed: false }
    }
}

impl Magcore87 {
    fn ask(&mut self, slot: usize) -> Vec<Out> {
        self.slot = slot;
        self.wait.restart();
        let (row, column, _) = MAGCORE87[slot];
        vec![Out::write(0, 32, &[0xF4, 3, 0, row, column, 0xFF])]
    }

    /// One key at a time: every other request goes to a key in use.
    fn ask_next(&mut self) -> Vec<Out> {
        self.hot = !self.hot && self.complete;
        if self.hot {
            if let Some(slot) = (1..=88).map(|i| (self.slot + i) % 88).find(|&i| self.depth[i] > 0) {
                return self.ask(slot);
            }
        }
        self.sweep = (self.sweep + 1) % 88;
        self.complete |= self.sweep == 0;
        self.ask(self.sweep)
    }
}

impl AnalogProtocol for Magcore87 {
    fn start(&mut self) -> Vec<Out> {
        (self.sweep, self.complete, self.depth) = (0, false, [0; 88]);
        if self.failed { Vec::new() } else { self.ask(0) }
    }

    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        let (row, column, _) = MAGCORE87[self.slot];
        if d.len() < 32 || d[..6] != [0xF4, 3, 0, row, column, 0] {
            return (None, Vec::new());
        }
        self.depth[self.slot] = d[6];
        self.failures = 0;
        let outs = self.ask_next();
        let keys = || MAGCORE87.iter().zip(&self.depth).filter(|(_, &v)| v > 0).map(|(k, &v)| (k.2, v as f64 / 255.0)).collect();
        (self.complete.then(keys), outs)
    }

    fn tick(&mut self, now: f64) -> Vec<Out> {
        if self.failed || !self.wait.over(now, 0.1) {
            return Vec::new();
        }
        self.failures += 1;
        self.failed = self.failures > 10;
        if self.failed { Vec::new() } else { self.ask(self.slot) }
    }

    fn problem(&self) -> Option<String> {
        self.failed.then(|| NO_ANSWER.to_string())
    }
}

// -------------------------------------------------------------------------------------- Neo65

const NEO_SLOTS: usize = 80;

pub struct Neo65 {
    keys: &'static [u16; NEO_SLOTS],
    /// Command, first key and how many, as last asked.
    asked: (u8, usize, usize),
    wait: Waiting,
    attempts: u32,
    stride: usize,
    range: [(u16, u16); NEO_SLOTS],
    raw: [u16; NEO_SLOTS],
    reason: Option<&'static str>,
}

impl Neo65 {
    pub fn new(product_id: u16) -> Self {
        Self {
            keys: if product_id == 0xEF65 { &NEO65_ISO } else { &NEO65_ANSI }, asked: (0xA9, 0, 0), wait: Waiting::default(), attempts: 0,
            stride: 0, range: [(0, 0); NEO_SLOTS], raw: [0; NEO_SLOTS], reason: None,
        }
    }

    fn ask(&mut self, command: u8, start: usize) -> Vec<Out> {
        let page = match command { 0xAA => 28 / self.stride, 0xA6 => 14, _ => 0 };
        self.asked = (command, start, page.min(NEO_SLOTS - start));
        self.wait.restart();
        vec![Out::write(0, 32, &[0xD0, command, start as u8, self.asked.2 as u8])]
    }

    /// One key's range from its record; None if it makes no sense.
    fn range(r: &[u8]) -> Option<(u16, u16)> {
        let axis = be16(r, 1) / 100 * 100;
        if axis == 0 {
            return Some((0, 0)); // no key here
        }
        let (top, bottom) = if r[0] != 0 { (be16(r, 5), be16(r, 7)) } else { (0, 0) };
        ((1000..=40000).contains(&axis) && top as u32 + (bottom as u32) < axis as u32).then(|| (top, axis - bottom))
    }

    fn fail(&mut self, why: &'static str) -> (Option<Keys>, Vec<Out>) {
        self.reason = Some(why);
        (None, Vec::new())
    }
}

impl AnalogProtocol for Neo65 {
    fn start(&mut self) -> Vec<Out> {
        self.attempts += 1;
        if self.reason.is_none() && self.attempts > ATTEMPTS {
            self.reason = Some(NO_ANSWER);
        }
        if self.reason.is_some() { Vec::new() } else { self.ask(0xA9, 0) }
    }

    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        let (command, start, count) = self.asked;
        if d.len() < 32 || self.reason.is_some() || d[..2] != [0xD0, command] {
            return (None, Vec::new());
        }
        if command == 0xA9 {
            self.stride = d[2] as usize;
            if !(9..=28).contains(&self.stride) {
                return self.fail("its firmware isn't a version Depthpad was written for");
            }
            return (None, self.ask(0xAA, 0));
        }
        if d[2..4] != [start as u8, count as u8] {
            return (None, Vec::new());
        }
        let next = start + count;
        if command == 0xAA {
            for i in 0..count {
                let Some(r) = Self::range(&d[4 + i * self.stride..]) else { return self.fail("the keyboard's calibration looks wrong") };
                self.range[start + i] = r;
            }
            if next < NEO_SLOTS {
                return (None, self.ask(0xAA, next));
            }
            if self.keys.iter().zip(&self.range).any(|(&k, r)| k != 0 && r.1 <= r.0) {
                return self.fail("the keyboard's calibration looks wrong");
            }
            return (None, self.ask(0xA6, 0));
        }
        for i in 0..count {
            let v = be16(d, 4 + 2 * i);
            if v > 40000 {
                return (None, self.start());
            }
            self.raw[start + i] = v;
        }
        if next < NEO_SLOTS {
            return (None, self.ask(0xA6, next));
        }
        self.attempts = 0;
        let mut keys = Keys::new();
        for ((&code, &(low, high)), &raw) in self.keys.iter().zip(&self.range).zip(&self.raw) {
            if code != 0 && raw > low {
                keys.insert(code, ((raw - low) as f64 / (high - low) as f64).min(1.0));
            }
        }
        (Some(keys), self.ask(0xA6, 0))
    }

    fn tick(&mut self, now: f64) -> Vec<Out> {
        if self.reason.is_none() && self.wait.over(now, 0.1) { self.start() } else { Vec::new() }
    }

    fn problem(&self) -> Option<String> {
        self.reason.map(str::to_string)
    }
}

// ------------------------------------------------------------------------------------- BOOM68

const PAGE: usize = 56;
/// The firmware's code as AA 12 reads it, and HallJoy's fingerprint (FNV-1a) of the stock 1.10.
const CODE: std::ops::Range<usize> = 0xC000 - 0x9600..0x1358C - 0x9600;
const STOCK: u64 = 0x1EA9_5D27_CAC2_A12E;
const DEPTHS: usize = 0x600;
const SWITCHES: usize = 0x1180;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Area {
    Code,
    /// The key at each sensor.
    Slots,
    /// The switch type at each key: some have 3.4 mm of travel, others 3.3.
    Switches,
    Depths,
}

pub struct Boom68 {
    stock: u64,
    area: Area,
    at: usize,
    wait: Waiting,
    attempts: u32,
    hash: u64,
    slots: Vec<u8>,
    switches: [u8; 128],
    raw: [u16; 128],
    sweeps: u32,
    reason: Option<&'static str>,
}

impl Default for Boom68 {
    fn default() -> Self {
        Self {
            stock: STOCK, area: Area::Code, at: 0, wait: Waiting::default(), attempts: 0, hash: 0, slots: Vec::new(),
            switches: [0; 128], raw: [0; 128], sweeps: 0, reason: None,
        }
    }
}

fn fnv(hash: u64, d: &[u8]) -> u64 {
    d.iter().fold(hash, |h, &b| (h ^ b as u64).wrapping_mul(1_099_511_628_211))
}

impl Boom68 {
    /// (command, where the area starts, its length in bytes)
    fn area(a: Area) -> (u8, usize, usize) {
        match a {
            Area::Code => (0x12, CODE.start, CODE.len()),
            Area::Slots => (0x12, CODE.end, 128),
            Area::Switches => (0x16, SWITCHES, 128),
            Area::Depths => (0x16, DEPTHS, 256),
        }
    }

    fn header(&self) -> [u8; 4] {
        let (command, base, len) = Self::area(self.area);
        let offset = ((base + self.at) as u16).to_le_bytes();
        [command, PAGE.min(len - self.at) as u8, offset[0], offset[1]]
    }

    fn ask(&mut self, area: Area, at: usize) -> Vec<Out> {
        (self.area, self.at) = (area, at);
        self.wait.restart();
        let h = self.header();
        vec![Out::write(0, 64, &[0xAA, h[0], h[1], h[2], h[3], 0, 1, 0])]
    }

    fn keys(&self) -> Keys {
        let mut keys = Keys::new();
        for (&slot, &raw) in self.slots.iter().zip(&self.raw) {
            let code = BOOM68.get(slot as usize).copied().unwrap_or(0);
            if code != 0 && raw > 0 {
                let full = if matches!(self.switches[slot as usize], 4 | 5 | 7) { 340.0 } else { 330.0 };
                keys.insert(code, (raw as f64 / full).min(1.0));
            }
        }
        keys
    }

    /// Every key has exactly one sensor.
    fn slots_ok(&self) -> bool {
        (0..128).all(|s| BOOM68[s] == 0 || self.slots.iter().filter(|&&v| v as usize == s).count() == 1)
    }
}

impl AnalogProtocol for Boom68 {
    fn start(&mut self) -> Vec<Out> {
        self.attempts += 1;
        if self.reason.is_none() && self.attempts > ATTEMPTS {
            self.reason = Some(NO_ANSWER);
        }
        if self.reason.is_some() {
            return Vec::new();
        }
        (self.hash, self.slots, self.raw) = (1_469_598_103_934_665_603, Vec::new(), [0; 128]);
        self.ask(Area::Code, 0)
    }

    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        if d.len() < 64 || self.reason.is_some() || d[0] != 0x55 || d[1..5] != self.header() {
            return (None, Vec::new());
        }
        let n = self.header()[1] as usize;
        let page = &d[8..8 + n];
        let next = self.at + n;
        match self.area {
            Area::Code => self.hash = fnv(self.hash, page),
            Area::Slots => self.slots.extend_from_slice(page),
            Area::Switches => self.switches[self.at..next].copy_from_slice(page),
            Area::Depths => {
                let values: Vec<u16> = (0..n / 2).map(|i| le16(page, 2 * i)).collect();
                let first = self.at / 2;
                let real = |i: usize| self.slots.get(first + i).is_some_and(|&s| BOOM68.get(s as usize).is_some_and(|&k| k != 0));
                if (0..n / 2).any(|i| real(i) && values[i] > 1000) {
                    return (None, self.start());
                }
                self.raw[first..first + n / 2].copy_from_slice(&values);
            }
        }
        if next < Self::area(self.area).2 {
            let keys = (self.area == Area::Depths && self.sweeps > 0).then(|| self.keys());
            return (keys, self.ask(self.area, next));
        }
        match self.area {
            Area::Code if self.hash != self.stock => {
                self.reason = Some("its firmware isn't the stock 1.10 Depthpad was written for");
                (None, Vec::new())
            }
            Area::Code => (None, self.ask(Area::Slots, 0)),
            Area::Slots if !self.slots_ok() => {
                self.reason = Some("the keyboard's sensor list isn't one Depthpad knows");
                (None, Vec::new())
            }
            Area::Slots => (None, self.ask(Area::Switches, 0)),
            Area::Switches => (None, self.ask(Area::Depths, 0)),
            Area::Depths => {
                (self.sweeps, self.attempts) = (self.sweeps.wrapping_add(1).max(1), 0);
                // switches can be changed for another type in the maker's software
                let area = if self.sweeps % 256 == 0 { Area::Switches } else { Area::Depths };
                (Some(self.keys()), self.ask(area, 0))
            }
        }
    }

    fn tick(&mut self, now: f64) -> Vec<Out> {
        if self.reason.is_none() && self.wait.over(now, 0.5) { self.start() } else { Vec::new() }
    }

    /// Nothing to show while it checks the firmware (a few hundred reads).
    fn event_driven(&self) -> bool {
        self.sweeps == 0
    }

    fn problem(&self) -> Option<String> {
        self.reason.map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magcore_reports_after_a_full_sweep_and_follows_keys_in_use() {
        let mut p = Magcore87::default();
        let mut o = p.start();
        let mut keys = None;
        for _ in 0..400 {
            let mut d = o[0].data.clone();
            let a = MAGCORE87.iter().find(|k| k.2 == 4).unwrap();
            assert!(p.input(0, &d).1.is_empty(), "an echo isn't an answer");
            d[5] = 0;
            d[6] = if (d[3], d[4]) == (a.0, a.1) { 51 } else { 0 };
            let (k, next) = p.input(0, &d);
            (keys, o) = (k.or(keys), next);
        }
        assert_eq!(keys.unwrap(), Keys::from([(4, 0.2)]));
    }

    #[test]
    fn neo65_reads_ranges_then_depths() {
        for pid in [0xEE65, 0xEF65] {
            let mut p = Neo65::new(pid);
            let mut o = p.start();
            let mut keys = None;
            for _ in 0..80 {
                let q = o[0].data.clone();
                let mut d = q.clone();
                match q[1] {
                    0xA9 => d[2] = 9,
                    0xAA => (0..q[3] as usize).for_each(|i| d[5 + 9 * i..7 + 9 * i].copy_from_slice(&4000u16.to_be_bytes())),
                    _ => for i in 0..q[3] as usize {
                        // slot 33 is A
                        let v: u16 = if q[2] as usize + i == 33 { 2000 } else { 0 };
                        d[4 + 2 * i..6 + 2 * i].copy_from_slice(&v.to_be_bytes());
                    },
                }
                let (k, next) = p.input(0, &d);
                (keys, o) = (k.or(keys), next);
            }
            assert_eq!(keys.unwrap(), Keys::from([(4, 0.5)]));
        }
    }

    #[test]
    fn boom68_checks_the_firmware_before_reading_depths() {
        let run = |stock: u64| {
            let mut p = Boom68 { stock, ..Default::default() };
            let mut o = p.start();
            let mut keys = None;
            for _ in 0..600 {
                let Some(q) = o.first().map(|o| o.data.clone()) else { break };
                let (at, n) = (le16(&q, 3) as usize, q[2] as usize);
                let mut d = vec![0u8; 64];
                d[0] = 0x55;
                d[1..5].copy_from_slice(&q[1..5]);
                if q[1] == 0x12 && at >= CODE.end {
                    (0..n).for_each(|i| d[8 + i] = (at - CODE.end + i) as u8);
                } else if q[1] == 0x16 && at < SWITCHES {
                    let a = BOOM68.iter().position(|&k| k == 4).unwrap();
                    for i in 0..n / 2 {
                        if (at - DEPTHS) / 2 + i == a {
                            d[8 + 2 * i..10 + 2 * i].copy_from_slice(&165u16.to_le_bytes());
                        }
                    }
                }
                let (k, next) = p.input(0, &d);
                (keys, o) = (k.or(keys), next);
            }
            (keys, p.problem())
        };
        let zeros = (0..CODE.len()).fold(1_469_598_103_934_665_603, |h, _| fnv(h, &[0]));
        assert_eq!(run(zeros).0.unwrap(), Keys::from([(4, 0.5)]));
        let (keys, problem) = run(STOCK);
        assert!(keys.is_none() && problem.is_some());
    }
}
