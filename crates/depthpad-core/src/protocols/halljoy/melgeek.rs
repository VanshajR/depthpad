//! MelGeek MADE68 Air (0416:0114) over USB, from HallJoy's `melgeek.rs` and `melgeek_hid.rs`.
//!
//! FF60:0061, 64-byte frames: 0A, command, length, 3 x 00, CRC-16 of the payload, payload. 94 reads
//! the report mode, 93 sets it: mode 2 streams every key, mode 1 only changes (frames 08 09 with
//! four bytes a key: number, position 0-46, sensor value). The maker's own page uses this mode
//! for its live view. Whatever mode the keyboard was in is put back when done.

use super::catalogs::MADE68;
use super::{le16, Waiting};
use crate::protocols::analog::{AnalogProtocol, Keys, Out};

const LEN: usize = 64;
const ATTEMPTS: u32 = 3;
const REPLY_SECS: f64 = 0.6;
/// Ask for the mode again when nothing arrived for this long.
const WATCHDOG_SECS: f64 = 3.0;
const FULL: u8 = 46;

fn crc(data: &[u8]) -> u16 {
    data.iter().fold(0xFFFF, |mut v, &b| {
        v ^= (b as u16) << 8;
        for _ in 0..8 {
            v = if v & 0x8000 != 0 { (v << 1) ^ 0x1021 } else { v << 1 };
        }
        v
    })
}

fn frame(command: u8, mode: Option<u8>) -> Out {
    let payload: Vec<u8> = mode.into_iter().collect();
    let sum = crc(&payload).to_le_bytes();
    let mut head = vec![0x0A, command, payload.len() as u8, 0, 0, 0, sum[0], sum[1]];
    head.extend(payload);
    Out::write(0, LEN, &head)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Mode,
    Confirm,
    Live,
}

pub struct MelGeek {
    step: Step,
    wait: Waiting,
    quiet: Waiting,
    attempts: u32,
    /// The mode the keyboard was in when we switched it.
    original: Option<u8>,
    mode: u8,
    position: [u8; 68],
    reason: Option<&'static str>,
}

impl Default for MelGeek {
    fn default() -> Self {
        Self {
            step: Step::Mode, wait: Waiting::default(), quiet: Waiting::default(), attempts: 0, original: None, mode: 0,
            position: [0; 68], reason: None,
        }
    }
}

impl MelGeek {
    fn keys(&self) -> Keys {
        MADE68.iter().zip(&self.position).filter(|(_, &p)| p > 0).map(|(&k, &p)| (k, p as f64 / FULL as f64)).collect()
    }
}

impl AnalogProtocol for MelGeek {
    fn start(&mut self) -> Vec<Out> {
        self.attempts += 1;
        if self.reason.is_none() && self.attempts > ATTEMPTS {
            self.reason = Some("the keyboard didn't switch to live reports");
        }
        if self.reason.is_some() {
            return self.stop();
        }
        self.step = Step::Mode;
        self.wait.restart();
        vec![frame(0x94, None)]
    }

    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        if d.len() < LEN || self.reason.is_some() {
            return (None, Vec::new());
        }
        let length = d[2] as usize;
        if !(1..=56).contains(&length) {
            return (None, Vec::new());
        }
        let payload = &d[8..8 + length];
        let sum = le16(d, 6);
        if d[..2] == [0x0A, 0x14] && (sum == 0 || sum == crc(payload)) {
            self.quiet.restart();
            return match (self.step, payload[0]) {
                (Step::Mode | Step::Live, 0) => {
                    (self.original, self.mode, self.step) = (Some(0), 2, Step::Confirm);
                    self.position = [0; 68];
                    self.wait.restart();
                    (None, vec![frame(0x93, Some(2)), frame(0x94, None)])
                }
                // it was streaming already, or does now
                (_, mode @ 1..=2) => {
                    (self.mode, self.step, self.attempts) = (mode, Step::Live, 0);
                    (Some(self.keys()), Vec::new())
                }
                _ => (None, Vec::new()),
            };
        }
        if self.step == Step::Live && d[..2] == [8, 9] && length % 4 == 0 && sum != 0 && sum == crc(payload)
            && payload.chunks_exact(4).all(|r| r[0] < 68)
        {
            self.quiet.restart();
            for r in payload.chunks_exact(4) {
                self.position[r[0] as usize] = r[1].min(FULL);
            }
            return (Some(self.keys()), Vec::new());
        }
        (None, Vec::new())
    }

    fn tick(&mut self, now: f64) -> Vec<Out> {
        if self.reason.is_some() {
            return Vec::new();
        }
        if self.step == Step::Live {
            // change-only reports are quiet by nature: ask whether the mode still holds
            return if self.mode == 1 && self.quiet.over(now, WATCHDOG_SECS) {
                self.quiet.restart();
                vec![frame(0x94, None)]
            } else {
                Vec::new()
            };
        }
        if self.wait.over(now, REPLY_SECS) { self.start() } else { Vec::new() }
    }

    fn problem(&self) -> Option<String> {
        self.reason.map(str::to_string)
    }

    fn event_driven(&self) -> bool {
        self.step == Step::Live && self.mode == 1
    }

    fn stop(&mut self) -> Vec<Out> {
        self.original.take().map(|mode| frame(0x93, Some(mode))).into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(head: [u8; 2], payload: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; LEN];
        (d[0], d[1], d[2]) = (head[0], head[1], payload.len() as u8);
        d[6..8].copy_from_slice(&crc(payload).to_le_bytes());
        d[8..8 + payload.len()].copy_from_slice(payload);
        d
    }

    #[test]
    fn switches_to_live_reports_and_back() {
        assert_eq!(crc(b"123456789"), 0x29B1);
        let mut p = MelGeek::default();
        p.start();
        let (_, o) = p.input(0, &reply([0x0A, 0x14], &[0]));
        assert_eq!((o[0].data[1], o[0].data[8], o[1].data[1]), (0x93, 2, 0x94));
        assert_eq!(p.input(0, &reply([0x0A, 0x14], &[2])).0, Some(Keys::new()));
        // key 31 is A
        let (keys, _) = p.input(0, &reply([8, 9], &[31, 23, 0, 0, 0, 46, 0, 0]));
        assert_eq!(keys.unwrap(), Keys::from([(4, 0.5), (0x29, 1.0)]));
        let mut broken = reply([8, 9], &[31, 46, 0, 0]);
        broken[9] = 1;
        assert!(p.input(0, &broken).0.is_none());
        let o = p.stop();
        assert_eq!((o[0].data[1], o[0].data[8]), (0x93, 0));
        assert!(p.stop().is_empty());
    }

    #[test]
    fn leaves_a_keyboard_that_was_already_streaming_as_it_was() {
        let mut p = MelGeek::default();
        p.start();
        assert!(p.input(0, &reply([0x0A, 0x14], &[1])).0.is_some());
        assert!(p.event_driven() && p.stop().is_empty());
    }
}
