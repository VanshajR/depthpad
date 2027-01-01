//! Keychron HE boards beyond AnalogSense's list (K3, K8, K10, Q6, Q12 HE, the Q HE 8K series, more
//! ISO and JIS layouts), from HallJoy's `keychron.rs`, `keychron_round.rs` and `keychron_hid.rs`.
//! Read-only.
//!
//! FF60:0061, 32-byte reports: A9, command, data. 01 asks for the version: a last byte of 45
//! marks the custom firmware that answers 31 with every key at once (30 a page); official
//! firmware is asked with 30 for one key at a time. Depth is 0-235, except on the K3 HE (174)
//! and the 8K boards (16 bits, the range comes from 50 or 10).

use super::catalogs::KEYCHRON;
use super::{le16, Waiting};
use crate::protocols::analog::{AnalogProtocol, Keys, Out};

pub struct Board {
    pub id: (u16, u16),
    pub rows: u8,
    pub columns: u8,
    /// Official firmware has no usable analog reading.
    pub far_only: bool,
    pub hids: &'static [u16],
}

pub fn find(vid: u16, pid: u16) -> Option<&'static Board> {
    KEYCHRON.iter().find(|b| b.id == (vid, pid))
}

const PAGE: usize = 30;
const ATTEMPTS: u32 = 3;
const REPLY_SECS: f64 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Version,
    /// 8K boards: the full travel, or (from 10) the unit it is given in.
    AxisRange,
    Unit,
    Far(usize),
    Single(usize),
}

pub struct Keychron {
    board: &'static Board,
    step: Step,
    wait: Waiting,
    attempts: u32,
    version: u8,
    /// Full travel of 8K and K3 boards (0: the 0-235 format).
    maximum: u16,
    next: usize,
    hot: bool,
    depth: Vec<f64>,
    reason: Option<&'static str>,
}

impl Keychron {
    pub fn new(board: &'static Board) -> Self {
        Self {
            board, step: Step::Version, wait: Waiting::default(), attempts: 0, version: 0, maximum: 0, next: 0, hot: false,
            depth: vec![0.0; board.hids.len()], reason: None,
        }
    }

    fn is_8k(&self) -> bool {
        matches!(self.board.id.1, 0x1010..=0x1012 | 0x1030..=0x1032 | 0x1050 | 0x1060)
    }

    fn is_k3(&self) -> bool {
        matches!(self.board.id.1, 0x0E30..=0x0E32)
    }

    fn ask(&mut self, step: Step) -> Vec<Out> {
        self.step = step;
        self.wait.restart();
        let columns = self.board.columns as usize;
        let head = match step {
            Step::Version => vec![0xA9, 0x01],
            Step::AxisRange => vec![0xA9, 0x50],
            Step::Unit => vec![0xA9, 0x10],
            Step::Far(_) => vec![0xA9, 0x31],
            Step::Single(slot) => vec![0xA9, 0x30, (slot / columns) as u8, (slot % columns) as u8],
        };
        vec![Out::write(0, 32, &head)]
    }

    /// One key at a time: every other request goes to a key in use.
    fn ask_next_key(&mut self) -> Vec<Out> {
        let n = self.depth.len();
        self.hot = !self.hot;
        let Step::Single(last) = self.step else {
            self.next = (0..n).find(|&i| self.board.hids[i] != 0).unwrap_or(0);
            return self.ask(Step::Single(self.next));
        };
        if self.hot {
            if let Some(slot) = (1..=n).map(|i| (last + i) % n).find(|&i| self.depth[i] > 0.0) {
                return self.ask(Step::Single(slot));
            }
        }
        self.next = (1..=n).map(|i| (self.next + i) % n).find(|&i| self.board.hids[i] != 0).unwrap_or(0);
        self.ask(Step::Single(self.next))
    }

    fn keys(&self) -> Keys {
        let mut keys = Keys::new();
        for (&code, &v) in self.board.hids.iter().zip(&self.depth) {
            if code != 0 && v > 0.0 {
                let e = keys.entry(code).or_insert(0.0);
                *e = e.max(v);
            }
        }
        keys
    }

    fn fail(&mut self, why: &'static str) -> Vec<Out> {
        self.reason = Some(why);
        Vec::new()
    }

    fn version_reply(&mut self, d: &[u8]) -> Vec<Out> {
        if d[31] == 0x45 {
            return self.ask(Step::Far(0));
        }
        self.version = d[2];
        if self.board.far_only {
            return self.fail("its official firmware doesn't send key depth. Firmware that does is at analogsense.org/firmware");
        }
        if self.is_8k() && self.version == 5 {
            return self.ask(if d[4] & 1 != 0 { Step::AxisRange } else { Step::Unit });
        }
        if self.is_k3() && self.version == 4 {
            self.maximum = 174;
        } else if self.is_8k() || self.is_k3() {
            return self.fail("its firmware isn't a version Depthpad was written for");
        }
        self.ask_next_key()
    }
}

fn byte_depth(v: u8) -> f64 {
    if v < 5 { 0.0 } else { (v as f64 / 235.0).min(1.0) }
}

impl AnalogProtocol for Keychron {
    fn start(&mut self) -> Vec<Out> {
        self.attempts += 1;
        if self.reason.is_none() && self.attempts > ATTEMPTS {
            self.reason = Some("the keyboard didn't answer analog requests");
        }
        if self.reason.is_some() {
            return Vec::new();
        }
        self.depth.fill(0.0);
        self.ask(Step::Version)
    }

    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        let command = match self.step {
            Step::Version => 0x01,
            Step::AxisRange => 0x50,
            Step::Unit => 0x10,
            Step::Far(_) => 0x31,
            Step::Single(_) => 0x30,
        };
        if self.reason.is_some() || d.len() < 32 || d[..2] != [0xA9, command] {
            return (None, Vec::new());
        }
        match self.step {
            Step::Version => (None, self.version_reply(d)),
            Step::AxisRange => {
                self.maximum = le16(d, 3);
                let outs = if self.maximum == 0 { self.ask(Step::Unit) } else { self.ask_next_key() };
                (None, outs)
            }
            Step::Unit => {
                // 3.35 mm, in 0.01 or 0.001 mm
                self.maximum = match d[8] { 2 => 335, 3 => 3350, _ => return (None, self.fail("the keyboard gave no depth scale")) };
                (None, self.ask_next_key())
            }
            Step::Far(page) => {
                for (v, &raw) in self.depth[page * PAGE..].iter_mut().zip(&d[2..32]) {
                    *v = byte_depth(raw);
                }
                // the firmware sends a last page even when nothing is left for it
                if page < self.depth.len() / PAGE {
                    self.step = Step::Far(page + 1);
                    self.wait.restart();
                    return (None, Vec::new());
                }
                self.attempts = 0;
                (Some(self.keys()), self.ask(Step::Far(0)))
            }
            Step::Single(slot) => {
                let columns = self.board.columns as usize;
                self.depth[slot] = if self.maximum == 0 {
                    byte_depth(d[if self.version >= 4 { 6 } else { 3 }])
                } else {
                    if d[3..5] != [(slot / columns) as u8, (slot % columns) as u8] {
                        return (None, Vec::new()); // a late reply for another key
                    }
                    let raw = if self.version == 5 { le16(d, 5) } else if d[6] < 5 { 0 } else { d[6] as u16 };
                    (raw as f64 / self.maximum as f64).min(1.0)
                };
                self.attempts = 0;
                (Some(self.keys()), self.ask_next_key())
            }
        }
    }

    fn tick(&mut self, now: f64) -> Vec<Out> {
        if self.reason.is_none() && self.wait.over(now, REPLY_SECS) { self.start() } else { Vec::new() }
    }

    fn problem(&self) -> Option<String> {
        self.reason.map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_reports_cover_boards_with_more_than_120_keys() {
        let board = find(0x3434, 0x0B60).unwrap(); // Q6 HE, 6 x 21
        let mut p = Keychron::new(board);
        p.start();
        let mut v = vec![0u8; 32];
        (v[0], v[1], v[31]) = (0xA9, 0x01, 0x45);
        p.input(0, &v);
        let right = board.hids.iter().position(|&h| h == 0x4F).unwrap();
        for page in 0..5 {
            let mut d = vec![0u8; 32];
            (d[0], d[1]) = (0xA9, 0x31);
            if right / PAGE == page {
                d[2 + right % PAGE] = 235;
            }
            let (keys, outs) = p.input(0, &d);
            assert_eq!(keys, (page == 4).then(|| Keys::from([(0x4F, 1.0)])));
            assert_eq!(outs.len(), (page == 4) as usize);
        }
    }

    #[test]
    fn official_firmware_is_refused_or_read_key_by_key() {
        let version = |v: u8, flags: u8| {
            let mut d = vec![0u8; 32];
            (d[0], d[1], d[2], d[4]) = (0xA9, 0x01, v, flags);
            d
        };
        let mut p = Keychron::new(find(0x3434, 0x0B60).unwrap());
        p.start();
        p.input(0, &version(3, 0));
        assert!(p.problem().is_some());

        let mut p = Keychron::new(find(0x3434, 0x1010).unwrap()); // Q1 HE 8K
        p.start();
        let o = p.input(0, &version(5, 1)).1;
        assert_eq!(o[0].data[..2], [0xA9, 0x50]);
        let mut d = vec![0u8; 32];
        (d[0], d[1]) = (0xA9, 0x50);
        d[3..5].copy_from_slice(&340u16.to_le_bytes());
        let mut o = p.input(0, &d).1;
        for _ in 0..200 {
            let q = o[0].data.clone();
            let mut d = vec![0u8; 32];
            (d[0], d[1], d[3], d[4]) = (0xA9, 0x30, q[2], q[3]);
            if (q[2], q[3]) == (0, 0) {
                d[5..7].copy_from_slice(&170u16.to_le_bytes());
            }
            o = p.input(0, &d).1;
        }
        assert_eq!(p.keys(), Keys::from([(0x29, 0.5)]));
    }
}
