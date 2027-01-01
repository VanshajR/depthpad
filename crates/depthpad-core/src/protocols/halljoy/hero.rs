//! AULA HERO84 HE, HERO 68 HE / Air / MINI, HERO 99 HE and WIN 68 HE Ultra (372E:103E), from
//! HallJoy's `hero_hid.rs` and `aula.rs`. Read-only.
//!
//! FF60:0061, 64-byte reports with ID 9: command, sub, 00 01 00, length, records, and a last byte
//! that makes the whole report sum to FF. 82/1 reads the board's ID, 94/2 the sensor values of up
//! to nine keys. The HERO84 also has each key's saved released and pressed values (94/5); on the
//! others the range is learned as keys move.

use super::catalogs::HEROES;
use super::{be16, Waiting};
use crate::protocols::analog::{AnalogProtocol, Keys, Out};

pub struct Hero {
    pub uuid: u64,
    /// HallJoy's layout name for it.
    pub name: &'static str,
    /// (key number, analog code)
    pub keys: &'static [(u8, u16)],
}

const ID: u8 = 9;
const LEN: usize = 63;
const BATCH: usize = 9;
const HERO84: u64 = 0x1100_0000_0005;
const ATTEMPTS: u32 = 3;
const REPLY_SECS: f64 = 0.2;
/// A key not read for this long counts as released.
const FRESH_SECS: f64 = 0.75;

fn request(command: u8, sub: u8, keys: &[u8]) -> Out {
    let length = if command == 0x82 { 6 } else { keys.len() * 2 };
    let mut o = Out::write(ID, LEN, &[command, sub, 0, 1, 0, length as u8]);
    for (i, &k) in keys.iter().enumerate() {
        o.data[7 + 2 * i] = k;
    }
    let sum = o.data.iter().fold(ID, |a, &b| a.wrapping_add(b));
    o.data[LEN - 1] = 255u8.wrapping_sub(sum);
    o
}

#[derive(Clone, Copy, Default)]
struct Travel {
    top: u16,
    bottom: u16,
    depth: f64,
    read_at: f64,
}

impl Travel {
    fn sample(&mut self, v: u16, fixed: bool, now: f64) {
        if v == 0 {
            return;
        }
        self.read_at = now;
        if !fixed {
            self.top = self.top.max(v);
            if self.bottom == 0 || v < self.bottom {
                self.bottom = v;
            }
        }
        let span = (self.top - self.bottom) as u32;
        if self.bottom == 0 || span <= 32 {
            self.depth = 0.0;
            return;
        }
        let down = (self.top.saturating_sub(v) as u32).min(span);
        // released below 0.85 %, pressed from 1.15 %
        let released = down * 2000 < span * if self.depth == 0.0 { 23 } else { 17 };
        self.depth = if released { 0.0 } else { down as f64 / span as f64 };
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Identity,
    Ranges(usize),
    Live,
}

pub struct HeroHe {
    step: Step,
    wait: Waiting,
    now: f64,
    attempts: u32,
    hero: Option<&'static Hero>,
    asked: Vec<usize>,
    next: usize,
    /// Alternate between keys in use and the rest.
    hot: bool,
    travel: Vec<Travel>,
    reason: Option<&'static str>,
}

impl Default for HeroHe {
    fn default() -> Self {
        Self {
            step: Step::Identity, wait: Waiting::default(), now: 0.0, attempts: 0, hero: None, asked: Vec::new(), next: 0, hot: false,
            travel: Vec::new(), reason: None,
        }
    }
}

impl HeroHe {
    fn fixed(&self) -> bool {
        self.hero.is_some_and(|h| h.uuid == HERO84)
    }

    fn ask(&mut self, step: Step) -> Vec<Out> {
        self.step = step;
        self.wait.restart();
        let Some(hero) = self.hero.filter(|_| step != Step::Identity) else {
            self.asked.clear();
            return vec![request(0x82, 1, &[])];
        };
        let n = hero.keys.len();
        self.asked = match step {
            Step::Ranges(at) => (at..(at + BATCH).min(n)).collect(),
            _ => {
                self.hot = !self.hot;
                let down: Vec<usize> = (0..n).filter(|&i| self.travel[i].depth > 0.0).take(BATCH).collect();
                if self.hot && !down.is_empty() {
                    down
                } else {
                    let batch = (0..BATCH).map(|i| (self.next + i) % n).collect();
                    self.next = (self.next + BATCH) % n;
                    batch
                }
            }
        };
        let keys: Vec<u8> = self.asked.iter().map(|&i| hero.keys[i].0).collect();
        vec![request(0x94, if step == Step::Live { 2 } else { 5 }, &keys)]
    }

    /// Whether `d` answers the last request.
    fn answers(&self, d: &[u8]) -> bool {
        let (command, sub) = match self.step { Step::Identity => (0x82, 1), Step::Ranges(_) => (0x94, 5), Step::Live => (0x94, 2) };
        let length = self.asked.len().max(1) * 6;
        d.len() >= LEN
            && d[..6] == [command, sub, 0, 1, 0, length as u8]
            && d[..LEN].iter().fold(ID, |a, &b| a.wrapping_add(b)) == 255
            && self.hero.is_none_or(|h| {
                self.asked.iter().enumerate().all(|(i, &k)| d[6 + 6 * i] == 0 && d[7 + 6 * i] == h.keys[k].0)
            })
    }
}

impl AnalogProtocol for HeroHe {
    fn start(&mut self) -> Vec<Out> {
        self.attempts += 1;
        if self.reason.is_none() && self.attempts > ATTEMPTS {
            self.reason = Some("the keyboard didn't answer analog requests");
        }
        if self.reason.is_some() {
            return Vec::new();
        }
        self.hero = None;
        self.ask(Step::Identity)
    }

    fn input(&mut self, id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        if id != ID || self.reason.is_some() || !self.answers(d) {
            return (None, Vec::new());
        }
        match self.step {
            Step::Identity => {
                let uuid = d[6..12].iter().fold(0u64, |a, &b| a << 8 | b as u64);
                self.hero = HEROES.iter().find(|h| h.uuid == uuid);
                let Some(hero) = self.hero else {
                    self.reason = Some("it's an AULA board Depthpad doesn't know the keys of yet");
                    return (None, Vec::new());
                };
                self.travel = vec![Travel::default(); hero.keys.len()];
                let next = if self.fixed() { Step::Ranges(0) } else { Step::Live };
                (None, self.ask(next))
            }
            Step::Ranges(at) => {
                for (i, &k) in self.asked.iter().enumerate() {
                    let (top, bottom) = (be16(d, 8 + 6 * i), be16(d, 10 + 6 * i));
                    if bottom != 0 && top <= 0x7FFF && top.saturating_sub(bottom) > 32 {
                        (self.travel[k].top, self.travel[k].bottom) = (top, bottom);
                    }
                }
                let next = if at + BATCH < self.travel.len() { Step::Ranges(at + BATCH) } else { Step::Live };
                (None, self.ask(next))
            }
            Step::Live => {
                let (fixed, now) = (self.fixed(), self.now);
                for (i, &k) in self.asked.iter().enumerate() {
                    self.travel[k].sample(be16(d, 8 + 6 * i) & 0x7FFF, fixed, now);
                }
                self.attempts = 0;
                let keys = self.hero.map_or(&[][..], |h| h.keys);
                let keys = keys.iter().zip(&self.travel)
                    .filter(|(_, t)| t.depth > 0.0 && now - t.read_at < FRESH_SECS)
                    .map(|(&(_, code), t)| (code, t.depth))
                    .collect();
                (Some(keys), self.ask(Step::Live))
            }
        }
    }

    fn tick(&mut self, now: f64) -> Vec<Out> {
        self.now = now;
        if self.reason.is_some() || !self.wait.over(now, REPLY_SECS) {
            return Vec::new();
        }
        // one lost reply: ask again; three in a row: start over
        self.attempts += 1;
        if self.attempts > ATTEMPTS { self.start() } else { self.ask(self.step) }
    }

    fn identity(&self) -> Option<String> {
        self.hero.map(|h| format!("{:012X}", h.uuid))
    }

    fn problem(&self) -> Option<String> {
        self.reason.map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(q: &Out, value: impl Fn(u8) -> (u16, u16)) -> Vec<u8> {
        let n = (q.data[5] as usize / 2).max(1);
        let n = if q.data[0] == 0x82 { 1 } else { n };
        let mut d = vec![0u8; LEN];
        d[..6].copy_from_slice(&[q.data[0], q.data[1], 0, 1, 0, 6 * n as u8]);
        if q.data[0] == 0x82 {
            d[6..12].copy_from_slice(&[0x11, 0, 0, 0, 0, 5]);
        } else {
            for i in 0..n {
                let key = q.data[7 + 2 * i];
                let (a, b) = value(key);
                d[7 + 6 * i] = key;
                d[8 + 6 * i..10 + 6 * i].copy_from_slice(&a.to_be_bytes());
                d[10 + 6 * i..12 + 6 * i].copy_from_slice(&b.to_be_bytes());
            }
        }
        d[LEN - 1] = 255u8.wrapping_sub(d.iter().fold(ID, |a, &b| a.wrapping_add(b)));
        d
    }

    #[test]
    fn hero84_uses_its_saved_ranges() {
        let mut p = HeroHe::default();
        let mut o = p.start();
        assert_eq!(o[0].data.iter().fold(ID, |a, &b| a.wrapping_add(b)), 255);
        while p.step != Step::Live {
            o = p.input(ID, &reply(&o[0], |_| (10000, 5000))).1;
        }
        assert_eq!(p.identity().as_deref(), Some("110000000005"));
        // key 43 is A, half way down
        let mut keys = Keys::new();
        for _ in 0..20 {
            let (k, next) = p.input(ID, &reply(&o[0], |k| (if k == 43 { 7500 } else { 10000 }, 0)));
            (keys, o) = (k.unwrap(), next);
        }
        assert_eq!(keys, Keys::from([(4, 0.5)]));
        // a reply for other keys is ignored
        let wrong = reply(&request(0x94, 2, &[200]), |_| (1, 0));
        assert_eq!(p.input(ID, &wrong), (None, Vec::new()));
    }
}
