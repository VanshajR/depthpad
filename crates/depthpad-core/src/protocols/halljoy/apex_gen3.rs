//! SteelSeries Apex Pro TKL Gen 3 (1038:1642) and Apex Pro Mini Wireless on its cable (1038:1626),
//! from HallJoy's `steelseries.rs`, `steelseries_gen3_hid.rs` and `steelseries_mini_hid.rs`.
//! Read-only, and only for the firmware HallJoy reviewed (1.19.7 and 3.24.1).
//!
//! Both use the vendor collection FFC0:0001 with 64-byte reports: firmware version, layout, each
//! sensor's calibrated range, then raw sensor values page by page.
//! - TKL Gen 3: 0x90 version, 0xF2 layout (0 ANSI, 1 ISO, 2 JIS), 0xF3/0x51 ranges (11 keys a
//!   page), 0xF3/0x50 depths (20 keys). Requests and replies name the keys by HID usage.
//! - Mini Wireless: 0xD0 and 05 90 versions, 0xB4 layout, 05 B1 ranges (15 sensors), 05 A2 depths
//!   (32 sensors; these replies carry no header).

use super::le16;
use crate::protocols::analog::{AnalogProtocol, Keys, Out};

const LEN: usize = 64;
const SENSORS: usize = 68;
const ADC_MAX: u16 = 4095;
const REPLY_SECS: f64 = 0.1;
const RANGE_REFRESH_SECS: f64 = 2.0;
const ATTEMPTS: u32 = 3;

/// The Gen 3's sensors by HID usage (240 is the SteelSeries key, its Fn).
const GEN3: [u8; SENSORS] = [
    53, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 45, 46, 137, 43, 20, 26, 8, 21, 23, 28, 24, 12, 18, 19, 47, 48, 49, 57, 4, 22,
    7, 9, 10, 11, 13, 14, 15, 51, 52, 50, 40, 225, 100, 29, 27, 6, 25, 5, 17, 16, 54, 55, 56, 135, 229, 224, 227, 226, 139,
    44, 138, 136, 230, 231, 240, 228, 42,
];
/// The Mini's sensors by analog code.
const MINI: [u16; SENSORS] = [
    41, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 45, 46, 0, 43, 20, 26, 8, 21, 23, 28, 24, 12, 18, 19, 47, 48, 49, 57, 4, 22,
    7, 9, 10, 11, 13, 14, 15, 51, 52, 0, 40, 225, 0, 29, 27, 6, 25, 5, 17, 16, 54, 55, 56, 0, 229, 224, 227, 226, 0, 44, 0,
    0, 230, 231, 1033, 228, 42,
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Version,
    /// The Mini's second processor.
    Version2,
    Layout,
    Ranges(usize),
    Depth(usize),
    Failed,
}

pub struct ApexGen3 {
    mini: bool,
    step: Step,
    sent_at: Option<f64>,
    now: f64,
    ranges_at: f64,
    attempts: u32,
    /// Analog code of each sensor on this layout (0: no such key).
    codes: [u16; SENSORS],
    layout: Option<&'static str>,
    ranges: [(u16, u16); SENSORS],
    next: [(u16, u16); SENSORS],
    raw: [u16; SENSORS],
    reason: Option<&'static str>,
}

impl ApexGen3 {
    pub fn new(product_id: u16) -> Self {
        Self {
            mini: product_id == 0x1626, step: Step::Version, sent_at: None, now: 0.0, ranges_at: 0.0, attempts: 0,
            codes: [0; SENSORS], layout: None, ranges: [(0, 0); SENSORS], next: [(0, 0); SENSORS], raw: [0; SENSORS], reason: None,
        }
    }

    fn range_page(&self, start: usize) -> usize {
        (if self.mini { 15 } else { 11 }).min(SENSORS - start)
    }

    fn depth_page(&self, start: usize) -> usize {
        (if self.mini { 32 } else { 20 }).min(SENSORS - start)
    }

    fn ask(&mut self, step: Step) -> Vec<Out> {
        self.step = step;
        self.sent_at = None;
        // a Gen 3 request names the keys it asks for
        let named = |head: &[u8], stride: usize, start: usize, count: usize| {
            let mut o = Out::write(0, LEN, head);
            for i in 0..count {
                o.data[head.len() + i * stride] = GEN3[start + i];
            }
            o
        };
        let o = match (step, self.mini) {
            (Step::Version, false) => Out::write(0, LEN, &[0x90]),
            (Step::Version, true) => Out::write(0, LEN, &[0xD0]),
            (Step::Version2, _) => Out::write(0, LEN, &[0x05, 0x90]),
            (Step::Layout, false) => Out::write(0, LEN, &[0xF2]),
            (Step::Layout, true) => Out::write(0, LEN, &[0xB4]),
            (Step::Ranges(s), false) => named(&[0xF3, 0x51, 0, self.range_page(s) as u8], 5, s, self.range_page(s)),
            (Step::Ranges(s), true) => Out::write(0, LEN, &[0x05, 0xB1, self.range_page(s) as u8, s as u8]),
            (Step::Depth(s), false) => named(&[0xF3, 0x50, self.depth_page(s) as u8], 3, s, self.depth_page(s)),
            (Step::Depth(s), true) => Out::write(0, LEN, &[0x05, 0xA2, self.depth_page(s) as u8, s as u8]),
            (Step::Failed, _) => return Vec::new(),
        };
        vec![o]
    }

    fn fail(&mut self, why: &'static str) -> Vec<Out> {
        self.reason = Some(why);
        self.step = Step::Failed;
        Vec::new()
    }

    fn first_ranges(&mut self) -> Vec<Out> {
        self.next = [(0, 0); SENSORS];
        self.ask(Step::Ranges(0))
    }

    fn set_gen3_layout(&mut self, layout: u8) {
        for (code, &key) in self.codes.iter_mut().zip(&GEN3) {
            let here = match layout {
                0 => !matches!(key, 50 | 100 | 135..=139),
                1 => !matches!(key, 49 | 135..=139),
                _ => !matches!(key, 49 | 100 | 231),
            };
            *code = match key {
                _ if !here => 0,
                240 => 0x409,
                _ => key as u16,
            };
        }
        self.layout = Some(["APEXPROTKLGEN3-1038-1642-ANSI", "APEXPROTKLGEN3-1038-1642-ISO", "APEXPROTKLGEN3-1038-1642-JIS"][layout as usize]);
    }

    /// Without a clear ANSI reply, keys whose place differs between regions are left out.
    fn set_mini_layout(&mut self, ansi: bool) {
        self.codes = MINI.map(|c| if !ansi && matches!(c, 40 | 42 | 49 | 229 | 230 | 231 | 0x409) { 0 } else { c });
        self.layout = ansi.then_some("APEXPROMINIWIRELESS-1038-1626-ANSI");
    }

    /// One page of ranges into `next`; false if `d` isn't that page.
    fn read_ranges(&mut self, d: &[u8], start: usize) -> bool {
        let count = self.range_page(start);
        if self.mini {
            if d[0] != 0xB1 || d[1] as usize != count || d[2] as usize != start {
                return false;
            }
            for i in 0..if d[3] == 0 { count } else { 0 } {
                let (lo, hi) = (le16(d, 4 + i * 4), le16(d, 6 + i * 4));
                self.next[start + i] = if hi > lo && hi <= ADC_MAX { (lo, hi) } else { (0, 0) };
            }
            return true;
        }
        if d[..5] != [0xF3, 0, 0x51, 0, count as u8] || (0..count).any(|i| d[5 + i * 5] != GEN3[start + i]) {
            return false;
        }
        for i in 0..count {
            let (hi, lo) = (le16(d, 6 + i * 5), le16(d, 8 + i * 5));
            if hi > ADC_MAX || lo > ADC_MAX {
                return false;
            }
            self.next[start + i] = if hi > lo + 16 { (lo, hi) } else { (0, 0) };
        }
        true
    }

    /// One page of raw depths; false if `d` isn't that page.
    fn read_depths(&mut self, d: &[u8], start: usize) -> bool {
        let count = self.depth_page(start);
        let at = |i: usize| if self.mini { le16(d, i * 2) } else { le16(d, 5 + i * 3) };
        let valid = if self.mini {
            (0..count).all(|i| self.codes[start + i] == 0 || at(i) <= ADC_MAX)
        } else {
            d[..4] == [0xF3, 0, 0x50, count as u8] && (0..count).all(|i| d[4 + i * 3] == GEN3[start + i] && at(i) <= ADC_MAX)
        };
        if valid {
            let page: Vec<u16> = (0..count).map(at).collect();
            self.raw[start..start + count].copy_from_slice(&page);
        }
        valid
    }

    fn keys(&self) -> Option<Keys> {
        let mut keys = Keys::new();
        for i in 0..SENSORS {
            let ((lo, hi), raw, code) = (self.ranges[i], self.raw[i], self.codes[i]);
            if code == 0 || hi <= lo {
                continue;
            }
            if !self.mini && !(124..=3970).contains(&raw) {
                return None; // a sensor outside its working window: not a real frame
            }
            if raw > lo {
                keys.insert(code, if raw >= hi { 1.0 } else { (raw - lo) as f64 / (hi - lo) as f64 });
            }
        }
        Some(keys)
    }
}

impl AnalogProtocol for ApexGen3 {
    fn start(&mut self) -> Vec<Out> {
        self.attempts += 1;
        if self.attempts > ATTEMPTS {
            return self.fail("the keyboard didn't answer analog requests");
        }
        self.ask(Step::Version)
    }

    fn input(&mut self, id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        if id != 0 || d.len() < LEN {
            return (None, Vec::new());
        }
        match self.step {
            Step::Version | Step::Version2 if self.mini => {
                if !d.starts_with(b"3.24.1\0") {
                    return (None, self.fail("its firmware isn't 3.24.1, the version Depthpad was written for"));
                }
                let next = if self.step == Step::Version { Step::Version2 } else { Step::Layout };
                return (None, self.ask(next));
            }
            Step::Version => {
                if d[..2] != [0x90, 0] || !d[2..].starts_with(b"1.19.7\0") {
                    return (None, self.fail("its firmware isn't 1.19.7, the version Depthpad was written for"));
                }
                return (None, self.ask(Step::Layout));
            }
            Step::Layout if self.mini => {
                self.set_mini_layout(d[..4] == [0; 4]);
                return (None, self.first_ranges());
            }
            Step::Layout => {
                if d[..2] != [0xF2, 0] || d[2] > 2 {
                    return (None, self.fail("the keyboard has a layout Depthpad doesn't know"));
                }
                self.set_gen3_layout(d[2]);
                return (None, self.first_ranges());
            }
            Step::Ranges(start) => {
                if !self.read_ranges(d, start) {
                    return (None, Vec::new()); // a late reply to something else
                }
                let next = start + self.range_page(start);
                if next < SENSORS {
                    return (None, self.ask(Step::Ranges(next)));
                }
                // the letters must be calibrated
                if (0..SENSORS).any(|i| (4..=29).contains(&self.codes[i]) && self.next[i].1 <= self.next[i].0) {
                    return (None, self.fail("the keyboard has no calibration for its main keys"));
                }
                (self.ranges, self.ranges_at, self.attempts) = (self.next, self.now, 0);
                return (None, self.ask(Step::Depth(0)));
            }
            Step::Depth(start) => {
                if !self.read_depths(d, start) {
                    return (None, Vec::new());
                }
                let next = start + self.depth_page(start);
                if next < SENSORS {
                    return (None, self.ask(Step::Depth(next)));
                }
                let keys = self.keys();
                // the Mini's ranges are only read once: its depth replies have no header, so a
                // late range page could pass for one
                let refresh = !self.mini && self.now - self.ranges_at >= RANGE_REFRESH_SECS;
                let outs = if refresh { self.first_ranges() } else { self.ask(Step::Depth(0)) };
                return (keys, outs);
            }
            Step::Version2 | Step::Failed => {}
        }
        (None, Vec::new())
    }

    fn tick(&mut self, now: f64) -> Vec<Out> {
        self.now = now;
        if self.step == Step::Failed {
            return Vec::new();
        }
        let sent = *self.sent_at.get_or_insert(now);
        if now - sent <= REPLY_SECS {
            return Vec::new();
        }
        if self.mini && self.step == Step::Layout {
            self.set_mini_layout(false); // it may not answer this one
            return self.first_ranges();
        }
        self.start()
    }

    fn identity(&self) -> Option<String> {
        self.layout.map(str::to_string)
    }

    fn problem(&self) -> Option<String> {
        (self.step == Step::Failed).then(|| self.reason.unwrap_or_default().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(head: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; LEN];
        d[..head.len()].copy_from_slice(head);
        d
    }

    #[test]
    fn tkl_gen3_session() {
        let mut p = ApexGen3::new(0x1642);
        assert_eq!(p.start()[0].data[0], 0x90);
        assert_eq!(p.input(0, &reply(b"\x90\x001.19.7\0")).1[0].data[0], 0xF2);
        let (_, o) = p.input(0, &reply(&[0xF2, 0, 1])); // ISO
        assert_eq!(p.identity().as_deref(), Some("APEXPROTKLGEN3-1038-1642-ISO"));
        assert_eq!(o[0].data[..10], [0xF3, 0x51, 0, 11, 53, 0, 0, 0, 0, 30]);
        while let Step::Ranges(s) = p.step {
            let n = p.range_page(s);
            let mut r = reply(&[0xF3, 0, 0x51, 0, n as u8]);
            for i in 0..n {
                r[5 + i * 5] = GEN3[s + i];
                r[6 + i * 5..8 + i * 5].copy_from_slice(&3000u16.to_le_bytes());
                r[8 + i * 5..10 + i * 5].copy_from_slice(&1000u16.to_le_bytes());
            }
            p.input(0, &r);
        }
        let mut keys = None;
        for s in [0usize, 20, 40, 60] {
            assert_eq!(p.step, Step::Depth(s));
            let n = p.depth_page(s);
            let mut r = reply(&[0xF3, 0, 0x50, n as u8]);
            for i in 0..n {
                r[4 + i * 3] = GEN3[s + i];
                let raw: u16 = if GEN3[s + i] == 0x1A { 2000 } else { 900 };
                r[5 + i * 3..7 + i * 3].copy_from_slice(&raw.to_le_bytes());
            }
            keys = p.input(0, &r).0;
        }
        assert_eq!(keys.unwrap(), Keys::from([(0x1A, 0.5)]));
    }

    #[test]
    fn mini_session() {
        let mut p = ApexGen3::new(0x1626);
        assert_eq!(p.start()[0].data[0], 0xD0);
        assert_eq!(p.input(0, &reply(b"3.24.1\0")).1[0].data[..2], [5, 0x90]);
        assert_eq!(p.input(0, &reply(b"3.24.1\0")).1[0].data[0], 0xB4);
        // no layout reply: region-dependent keys are left out
        p.tick(1.0);
        assert_eq!(p.tick(1.2)[0].data[..4], [5, 0xB1, 15, 0]);
        assert_eq!((p.identity(), p.codes[41], p.codes[16]), (None, 0, 0x1A));
        assert!(p.input(0, &reply(&[0; 4])).1.is_empty()); // the layout reply, late
        while let Step::Ranges(s) = p.step {
            let n = p.range_page(s);
            let mut r = reply(&[0xB1, n as u8, s as u8, 0]);
            for i in 0..n {
                r[4 + i * 4..6 + i * 4].copy_from_slice(&1000u16.to_le_bytes());
                r[6 + i * 4..8 + i * 4].copy_from_slice(&3000u16.to_le_bytes());
            }
            p.input(0, &r);
        }
        let mut r = reply(&[]);
        r[32..34].copy_from_slice(&2500u16.to_le_bytes()); // sensor 16, W
        p.input(0, &r);
        p.input(0, &reply(&[]));
        assert_eq!(p.input(0, &reply(&[])).0.unwrap(), Keys::from([(0x1A, 0.75)]));
    }

    #[test]
    fn other_firmware_is_left_alone() {
        let mut p = ApexGen3::new(0x1642);
        p.start();
        assert!(p.input(0, &reply(b"\x90\x001.20.0\0")).1.is_empty());
        assert!(p.problem().unwrap().contains("1.19.7"));
    }
}
