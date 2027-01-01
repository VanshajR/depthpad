//! Analog protocols of other Hall-effect keyboards, ported from AnalogSense's JavaScript SDK
//! (https://github.com/AnalogSense/JavaScript-SDK, MIT licence, Copyright (c) 2024 Calamity, Inc.).
//! Nobody has tried these with Depthpad yet: the models using them are marked untested.
//!
//! Each protocol is pure: it says what to send to the keyboard and turns its input reports into
//! the set of pressed keys (HID usage, depth 0..1). The driver in `platform::drivers::analog`
//! does the I/O. Reports are given without their report ID, which is passed separately.


use super::analogsense_tables as t;

pub use super::analog::{AnalogProtocol, Keys, Out};

fn out(report_id: u8, len: usize, head: &[u8]) -> Out {
    Out::write(report_id, len, head)
}

fn be16(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*d.get(i)?, *d.get(i + 1)?]))
}

// ------------------------------------------------------------------------------------- Wooting

/// Wooting analog interface v1 (usage page FF54): big-endian u16 usage, u8 value, repeated.
pub struct WootingV1;

impl AnalogProtocol for WootingV1 {
    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        let mut keys = Keys::new();
        let mut i = 0;
        while let (Some(code), Some(&v)) = (be16(d, i), d.get(i + 2)) {
            if code == 0 {
                break;
            }
            keys.insert(code, v as f64 / 255.0);
            i += 3;
        }
        (Some(keys), Vec::new())
    }
}

/// Wooting analog interface v2 (usage page FF53, firmware 2.13+): 4-byte entries of position,
/// key code, namespace and the low value bits, then the high value bits; 10-bit values.
pub struct WootingV2;

impl AnalogProtocol for WootingV2 {
    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        let mut keys = Keys::new();
        for e in d.chunks_exact(4) {
            let (code, packed, hi) = (e[1] as u16, e[2], e[3] as u16);
            let namespace = ((packed >> 2) & 0xF) as u16;
            let usage = (namespace << 8) | code;
            let value = (hi << 2) | ((packed >> 6) & 0x3) as u16;
            if usage == 0 {
                break;
            }
            if value != 0 && namespace == 0 {
                keys.insert(usage, value as f64 / 1023.0);
            }
        }
        (Some(keys), Vec::new())
    }
}

// --------------------------------------------------------------------------------------- Razer

/// Razer Huntsman analog reports (report 7 on the V2 Analog and Mini Analog; report 11 with a
/// third byte per key on the V3 Pro family). Razer Synapse must be running for them to be sent.
pub struct Razer {
    pub report_id: u8,
}

impl AnalogProtocol for Razer {
    fn input(&mut self, id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        if id != self.report_id {
            return (None, Vec::new());
        }
        let step = if self.report_id == 11 { 3 } else { 2 };
        let mut keys = Keys::new();
        for e in d.chunks(step) {
            let (Some(&code), Some(&v)) = (e.first(), e.get(1)) else { break };
            if code == 0 {
                break;
            }
            if let Some(u) = t::lookup(t::RAZER, code) {
                keys.insert(u, v as f64 / 255.0);
            }
        }
        (Some(keys), Vec::new())
    }
}

// --------------------------------------------------------------------------------------- NuPhy

/// How a board on the NuPhy driver fills in its A0 records (all big-endian; from HallJoy's
/// `nuphy.rs` and `bloody.rs`).
#[derive(Clone, Copy, PartialEq)]
enum A0 {
    /// Travel at bytes 4-5, out of this.
    Fixed(u16),
    /// The Air75 HE: calibrated travel at bytes 6-7 and its maximum at 14-15. Older firmware only
    /// has the travel at 4-5, out of 1600.
    Air75,
    /// The Field75 HE V2: travel at bytes 6-7, maximum at 14-15.
    Field75V2,
    /// DrunkDeer boards on NuPhy's vendor ID: travel at bytes 6-7, 0-400; A1 resets every key.
    DrunkDeer,
    /// WINMIX 106: travel at bytes 6-7, 0-341.
    Winmix,
    /// CritHit C-LAVA 81 PRO and Bloody MS98 Plus: travel at bytes 6-7, full 5 short of the stroke at 14-15.
    CritHit,
    Bloody,
    /// Redragon Otiim K729: travel at bytes 6-7 out of the stroke at 14-15.
    Otiim,
}

/// NuPhy and the other boards with its firmware: one A0 record per key change: type, class,
/// scancode, travel. As fixed in HallJoy's copy of AnalogSense, scancodes above 0xFF are
/// modifiers or Fn. Listening only: nothing is ever sent.
pub struct Nuphy {
    keys: Keys,
    format: A0,
}

impl Nuphy {
    pub fn new(product_id: u16) -> Self {
        let format = match product_id {
            0x6120 => A0::Air75,
            0xFEE0 => A0::Fixed(1600),
            0x6132 => A0::Field75V2,
            0x6131 => A0::Winmix,
            0xFB3E | 0xFB5E | 0xFB5C | 0xFB63 | 0xFB50 | 0xFB42 | 0xFB7B => A0::DrunkDeer,
            0x9054 => A0::CritHit,
            0xBA49 => A0::Bloody,
            0xFB3A | 0xFB52 => A0::Otiim,
            _ => A0::Fixed(800),
        };
        Self { keys: Keys::new(), format }
    }
}

/// A NuPhy scancode's usage (modifiers and Fn have their own codes).
fn nuphy_usage(code: u16) -> Option<u16> {
    Some(match code {
        1..=0xFF => code,
        c if c & 0xFF == 0 && c.is_power_of_two() => 0xE0 + (c >> 8).trailing_zeros() as u16,
        0xFF05 => 0x409,
        _ => return None,
    })
}

impl A0 {
    /// The analog code of a record: byte 1 is its class (0x10 keyboard, 0xF0 firmware keys).
    fn code(self, r: &[u8]) -> Option<u16> {
        let (class, hi, lo) = (r[1], r[2], r[3]);
        let modifier = hi.is_power_of_two().then(|| 0xE0 + hi.trailing_zeros() as u16);
        let code = match self {
            A0::Fixed(_) | A0::Air75 | A0::Field75V2 => nuphy_usage(u16::from_be_bytes([hi, lo]))?,
            A0::Winmix if !matches!(class, 0x10 | 0xF0) => return None,
            A0::Winmix => nuphy_usage(u16::from_be_bytes([hi, lo]))?,
            A0::DrunkDeer => match (class, hi, lo) {
                (0x10, ..) if modifier.is_some() => modifier?,
                (0x10, _, hid) => hid as u16,
                (0xF0, 0xFF, 1) => 0x409,
                (0xF0, 0xFF, 2) | (0xE0, 0, _) => 0x403, // the DrunkDeer key
                _ => return None,
            },
            A0::Otiim => match (class, hi, lo) {
                (0x10, 0, hid) if hid < 0xE0 => hid as u16,
                (0x10, _, 0) => modifier?,
                (0xF0, 0xFF, 1) => 0x409,
                _ => return None,
            },
            A0::CritHit | A0::Bloody => match (class, hi, lo) {
                (0x10, 0, 0xC0) if self == A0::Bloody => 0x46, // its logo key, as Print Screen
                (0x10, 0, hid) => hid as u16,
                (0x10, ..) => modifier?,
                (0xF0, 0xFF, _) => 0x409,
                _ => return None,
            },
        };
        (code != 0).then_some(code)
    }

    /// Key depth, 0..1, or None for a record that makes no sense.
    fn depth(self, r: &[u8]) -> Option<f64> {
        let (old, travel) = (be16(r, 4)?, be16(r, 6)?);
        let stroke = be16(r, 14);
        let of = |v: u16, max: u16| (v as f64 / max as f64).min(1.0);
        match self {
            A0::Fixed(full) => (old <= full).then(|| of(old, full)),
            A0::Air75 => match stroke.filter(|&s| s > 0) {
                Some(s) => Some(of(travel, s)),
                None => (old <= 1600).then(|| of(old, 1600)),
            },
            A0::Field75V2 if travel == 0 => Some(0.0),
            A0::Field75V2 => stroke.filter(|&s| s > 0).map(|s| of(travel, s)),
            A0::DrunkDeer => Some(of(travel, 400)),
            A0::Winmix => Some(of(travel, 341)),
            A0::Otiim => stroke.filter(|s| (1..=0x1FF).contains(s) && travel <= *s).map(|s| of(travel, s)),
            A0::CritHit | A0::Bloody => stroke.filter(|&s| s > 5 && s != 0xFFFF && travel != 0xFFFF).map(|s| of(travel, s - 5)),
        }
    }
}

impl AnalogProtocol for Nuphy {
    fn input(&mut self, id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        // the record starts with A0, whether that is the report ID or its first byte
        let r: Vec<u8> = if matches!(id, 0xA0 | 0xA1) { std::iter::once(id).chain(d.iter().copied()).collect() } else { d.to_vec() };
        if self.format == A0::DrunkDeer && r.first() == Some(&0xA1) {
            self.keys.clear();
            return (Some(Keys::new()), Vec::new());
        }
        if r.len() < 8 || r[0] != 0xA0 {
            return (None, Vec::new());
        }
        let (Some(usage), Some(depth)) = (self.format.code(&r), self.format.depth(&r)) else { return (None, Vec::new()) };
        if depth == 0.0 {
            self.keys.remove(&usage);
        } else {
            self.keys.insert(usage, depth);
        }
        (Some(self.keys.clone()), Vec::new())
    }
}

// ----------------------------------------------------------------------------------- DrunkDeer

/// DrunkDeer: poll with report 4 (b6 03 01); the answer comes in three parts (n = 0, 1, 2) of 59
/// key values each: 0..40 (0.1 mm), or 0..200 (0.01 mm) on newer firmware. Report 4 a0 02 asks
/// which model and firmware it is (from HallJoy's `halljoy_drunkdeer_identity.h`: a three-byte
/// signature per model). The A75 Ultra and Master are asked with fd 03 01 instead and answer in five
/// parts of 30 u16 values, 0..660. Each model's key matrix is HallJoy's (`drunkdeer_catalog.rs`).
#[derive(Default)]
pub struct DrunkDeer {
    keys: Keys,
    last_poll: f64,
    product_id: u16,
    model: Option<&'static str>,
    fine: bool,
    wide: bool,
    /// The matrix of the model it says it is (AnalogSense's common one until then).
    map: Option<&'static [u16; 126]>,
    parts: u8,
}

/// The matrix for a signature, and whether the model answers in the wide format.
fn drunkdeer_map(d: &[u8]) -> Option<(&'static [u16; 126], bool)> {
    use super::drunkdeer_tables as m;
    Some(match (*d.get(4)?, *d.get(5)?, *d.get(6)?) {
        (11, 1, 1) | (11, 4, 1) => (&m::A75_ANSI, false),
        (11, 4, 3) => (&m::A75_PRO, false),
        (11, 4, 2) => (&m::A75_ISO, false),
        (11, 4, 4) => (&m::A75_ANSI, true),
        (11, 5, 4) => (&m::A75_MASTER, true),
        (11, 3, 1) | (11, 3, 3) | (11, 19, 1) | (11, 21, 1) => (&m::G60, false),
        (11, 2, 1) | (15, 1, 1) | (11, 2, 3) | (11, 2, 5) | (11, 16, 1) | (11, 18, 1) => (&m::G65, false),
        (11, 4, 5) => (&m::G75_ANSI, false),
        (11, 4, 7) => (&m::G75_JIS, false),
        _ => return None,
    })
}

/// Whether an identity reply's firmware sends 0.01 mm travel (AnalogSense's table: the first
/// firmware version that does, per model signature).
fn drunkdeer_fine(d: &[u8]) -> bool {
    if d.len() < 9 || d[0] != 0xA0 || d[1] != 2 || d[2] != 0 {
        return false;
    }
    let since = match (d[4], d[5], d[6]) {
        (11, 1, 1) | (11, 4, 1) => 35,                 // A75
        (11, 4, 2) => 25,                              // A75 ISO
        (11, 4, 3) => 17,                              // A75 Pro
        (11, 4, 5) => 13,                              // G75
        (11, 4, 7) => 6,                               // G75 JP
        (11, 2, 1) | (15, 1, 1) => 19,                 // G65
        (11, 3, 1) => 21,                              // G60
        (11, 2, 3) | (11, 3, 3) => 0,                  // newer G65, G60
        (11, 16, 1) | (11, 18, 1) | (11, 19, 1) | (11, 21, 1) => 0,
        _ => return false,
    };
    // the version's decimal digits are split over two bytes: 5, 3 is 35 (DrunkDeer's driver joins
    // them as text; HallJoy does the same)
    let (low, high) = (d[7] as u32, d[8] as u32);
    let scale = if low >= 100 { 1000 } else if low >= 10 { 100 } else { 10 };
    high * scale + low >= since
}

/// The model a DrunkDeer identity reply names, if it fits the product ID it came from.
pub fn drunkdeer_model(d: &[u8], product_id: u16) -> Option<&'static str> {
    if d.len() < 7 || d[0] != 0xA0 || d[1] != 2 || d[2] != 0 {
        return None;
    }
    let (name, pid) = match (d[4], d[5], d[6]) {
        (11, 1, 1) | (11, 4, 1) => ("DrunkDeer A75 ANSI", 0x2383),
        (11, 4, 3) => ("DrunkDeer A75 Pro", 0x2383),
        (11, 4, 2) => ("DrunkDeer A75 ISO", 0x2383),
        (11, 3, 1) => ("DrunkDeer G60 ANSI", 0x2384),
        (11, 2, 1) | (15, 1, 1) => ("DrunkDeer G65 ANSI", 0x2382),
        (11, 4, 5) => ("DrunkDeer G75 ANSI", 0x2386),
        (11, 4, 7) => ("DrunkDeer G75 JIS", 0x2391),
        (11, 4, 4) if matches!(product_id, 0x2383 | 0x2387) => ("DrunkDeer A75 Ultra", product_id),
        _ => return None,
    };
    (pid == product_id || product_id == 0x238F).then_some(name)
}

impl DrunkDeer {
    pub fn new(product_id: u16) -> Self {
        Self { product_id, ..Default::default() }
    }
    fn poll(&self) -> Out {
        out(0x04, 63, &[if self.wide { 0xFD } else { 0xB6 }, 0x03, 0x01])
    }
    /// One part of the wide answer: FD 06 <part>, then 30 little-endian values.
    fn wide_part(&mut self, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        let (Some(map), true) = (self.map, d.len() >= 63 && d[..2] == [0xFD, 0x06] && d[2] < 5) else { return (None, Vec::new()) };
        let n = d[2] as usize;
        if n == 0 {
            self.keys.clear();
            self.parts = 0;
        }
        for i in 0..30.min(map.len() - n * 30) {
            let v = u16::from_le_bytes([d[3 + i * 2], d[4 + i * 2]]);
            if v >= 40 && map[n * 30 + i] != 0 {
                self.keys.insert(map[n * 30 + i], (v as f64 / 660.0).min(1.0));
            }
        }
        self.parts |= 1 << n;
        if n == 4 {
            let complete = std::mem::take(&mut self.parts) == 0b11111;
            return (complete.then(|| self.keys.clone()), vec![self.poll()]);
        }
        (None, Vec::new())
    }
}

impl AnalogProtocol for DrunkDeer {
    fn start(&mut self) -> Vec<Out> {
        vec![out(0x04, 63, &[0xA0, 0x02]), self.poll()]
    }
    fn identity(&self) -> Option<String> {
        self.model.map(str::to_string)
    }
    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        if d.first() == Some(&0xA0) {
            if let Some(m) = drunkdeer_model(d, self.product_id) {
                self.model = Some(m);
            }
            if d.get(1..3) == Some(&[2, 0]) {
                self.fine = drunkdeer_fine(d);
                if let Some((map, wide)) = drunkdeer_map(d) {
                    (self.map, self.wide) = (Some(map), wide);
                    if wide {
                        self.keys.clear();
                        return (None, vec![self.poll()]);
                    }
                }
            }
            return (None, Vec::new());
        }
        if self.wide {
            return self.wide_part(d);
        }
        let Some(&n) = d.get(3) else { return (None, Vec::new()) };
        let full = if self.fine { 200.0 } else { 40.0 };
        if n == 0 {
            self.keys.clear();
        }
        for (i, &v) in d.iter().enumerate().skip(4) {
            if v != 0 {
                let at = n as u16 * 59 + (i as u16 - 4);
                let code = match self.map {
                    Some(m) => m.get(at as usize).copied().filter(|&c| c != 0),
                    None => t::lookup(t::DRUNKDEER, at),
                };
                if let Some(u) = code {
                    self.keys.insert(u, (v as f64 / full).min(1.0));
                }
            }
        }
        if n == 2 { (Some(self.keys.clone()), vec![self.poll()]) } else { (None, Vec::new()) }
    }
    fn tick(&mut self, now: f64) -> Vec<Out> {
        // keep polling even if an answer went missing
        if now - self.last_poll > 0.05 {
            self.last_poll = now;
            vec![self.poll()]
        } else {
            Vec::new()
        }
    }
}

// --------------------------------------------------------------------------- Keychron, Lemokey

/// Keychron and Lemokey HE boards: with the custom firmware's full analog report (byte 31 of
/// the hello reply = 0x45) all keys come in four parts of 30; otherwise keys are polled one by
/// one by matrix row and column (slow on official firmware).
pub struct Keychron {
    rows: usize,
    cols: usize,
    layout: &'static [u16],
    state: KcState,
    index: usize,
    keys: Keys,
}

enum KcState {
    Hello,
    Full,
    Single { travel_at: usize },
}

impl Keychron {
    pub fn new(matrix: (usize, usize, &'static [u16])) -> Self {
        Self { rows: matrix.0, cols: matrix.1, layout: matrix.2, state: KcState::Hello, index: 0, keys: Keys::new() }
    }
    fn all() -> Out {
        out(0, 32, &[0xA9, 0x31])
    }
    /// The request for the next key that exists, from `index` on.
    fn single(&mut self) -> Out {
        let size = self.rows * self.cols;
        for _ in 0..size {
            if self.layout[self.index] != 0 {
                break;
            }
            self.index = (self.index + 1) % size;
        }
        out(0, 32, &[0xA9, 0x30, (self.index / self.cols) as u8, (self.index % self.cols) as u8])
    }
    fn set(&mut self, usage: u16, travel: u8) {
        if usage == 0 || usage == 0x409 {
            return;
        }
        if travel >= 5 {
            self.keys.insert(usage, (travel as f64 / 235.0).min(1.0));
        } else {
            self.keys.remove(&usage);
        }
    }
}

impl AnalogProtocol for Keychron {
    fn start(&mut self) -> Vec<Out> {
        vec![out(0, 32, &[0xA9, 0x01])]
    }
    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        let size = self.rows * self.cols;
        match self.state {
            KcState::Hello => {
                let version = d.get(2).copied().unwrap_or(0);
                self.index = 0;
                if d.get(31) == Some(&0x45) {
                    self.state = KcState::Full;
                    (None, vec![Self::all()])
                } else {
                    self.state = KcState::Single { travel_at: if version >= 4 { 6 } else { 3 } };
                    (None, vec![self.single()])
                }
            }
            KcState::Full => {
                for i in 0..30 {
                    let li = self.index * 30 + i;
                    if li < size {
                        self.set(self.layout[li], d.get(2 + i).copied().unwrap_or(0));
                    }
                }
                self.index += 1;
                if self.index == 4 {
                    self.index = 0;
                    (Some(self.keys.clone()), vec![Self::all()])
                } else {
                    (None, Vec::new())
                }
            }
            KcState::Single { travel_at } => {
                self.set(self.layout[self.index], d.get(travel_at).copied().unwrap_or(0));
                self.index = (self.index + 1) % size;
                (Some(self.keys.clone()), vec![self.single()])
            }
        }
    }
}

// ------------------------------------------------------------------------------------ MadLions

/// MadLions: polled four keys at a time from an offset; big-endian travel at 7 + i*5 + 3, 0..350.
pub struct MadLions {
    layout: &'static [u16],
    offset: usize,
    keys: Keys,
}

impl MadLions {
    pub fn new(sixty: bool) -> Self {
        Self { layout: if sixty { t::MADLIONS_60 } else { t::MADLIONS_68 }, offset: 0, keys: Keys::new() }
    }
    fn request(&self) -> Out {
        out(0, 32, &[0x02, 0x96, 0x1C, 0x00, 0x00, 0x00, self.offset as u8, 0x04])
    }
}

impl AnalogProtocol for MadLions {
    fn start(&mut self) -> Vec<Out> {
        vec![self.request()]
    }
    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        for i in 0..4 {
            let Some(&usage) = self.layout.get(self.offset + i) else { continue };
            if usage == 0 || usage == 0x409 {
                continue;
            }
            match be16(d, 7 + i * 5 + 3) {
                Some(0) | None => {
                    self.keys.remove(&usage);
                }
                Some(travel) => {
                    self.keys.insert(usage, (travel as f64 / 350.0).min(1.0));
                }
            }
        }
        self.offset += 4;
        if self.offset >= self.layout.len() {
            self.offset = 0;
        }
        (Some(self.keys.clone()), vec![self.request()])
    }
}

// ------------------------------------------------------------------------- Bytech (Redragon)

/// Bytech BY3265H boards (Redragon K709 HE, possibly RK68 HE, DAREU COOL68 8K): report 9 with
/// command 0x97 and a checksum; each answer lists pressed keys with their distance, 0..355.
#[derive(Default)]
pub struct Bytech {
    last_poll: f64,
}

impl Bytech {
    pub fn poll() -> Out {
        let mut d = vec![0u8; 63];
        d[0] = 0x97;
        let sum: u32 = 9 + d[..62].iter().map(|&b| b as u32).sum::<u32>();
        d[62] = 255 - (sum % 256) as u8;
        Out::write(9, 63, &d)
    }
}

impl AnalogProtocol for Bytech {
    fn start(&mut self) -> Vec<Out> {
        vec![Self::poll()]
    }
    fn input(&mut self, _id: u8, d: &[u8]) -> (Option<Keys>, Vec<Out>) {
        if d.first() != Some(&0x97) || d.get(1) != Some(&0x01) {
            return (None, Vec::new());
        }
        let mut keys = Keys::new();
        let count = d.get(5).copied().unwrap_or(0) as usize;
        for i in (0..count).step_by(4) {
            let (Some(pos), Some(dist)) = (be16(d, 6 + i), be16(d, 8 + i)) else { break };
            if let Some(u) = t::lookup(t::BYTECH, pos) {
                if dist > 10 {
                    keys.insert(u, (dist as f64 / 355.0).min(1.0));
                }
            }
        }
        (Some(keys), vec![Self::poll()])
    }
    fn tick(&mut self, now: f64) -> Vec<Out> {
        if now - self.last_poll > 1.0 {
            self.last_poll = now;
            vec![Self::poll()]
        } else {
            Vec::new()
        }
    }
}

/// The protocol a driver name and the opened collection call for.
pub fn for_driver(driver: &str, product_id: u16, usage_page: u16) -> Option<Box<dyn AnalogProtocol>> {
    Some(match driver {
        "wooting" => {
            if usage_page == 0xFF54 { Box::new(WootingV1) } else { Box::new(WootingV2) }
        }
        "razer" => Box::new(Razer { report_id: if matches!(product_id, 0x02A6 | 0x02A7 | 0x02B0) { 11 } else { 7 } }),
        "nuphy" => Box::new(Nuphy::new(product_id)),
        "drunkdeer" => Box::new(DrunkDeer::new(product_id)),
        "keychron" => Box::new(Keychron::new(match product_id {
            0x0B10..=0x0B12 => t::KEYCHRON_Q1_HE,
            0x0B30 => t::KEYCHRON_Q3_HE,
            0x0B50 => t::KEYCHRON_Q5_HE,
            0x0610 => t::LEMOKEY_P1_HE,
            0x0611 => t::LEMOKEY_P1_HE_ISO,
            0x0E40 => t::KEYCHRON_K4_HE,
            0x0E60 => t::KEYCHRON_K6_HE,
            0x0B20 => t::KEYCHRON_Q2_HE,
            0x0B40 => t::KEYCHRON_Q4_HE,
            _ => t::KEYCHRON_K2_HE,
        })),
        "madlions" => Box::new(MadLions::new(matches!(product_id, 0x1053 | 0x1054 | 0x1055 | 0x1056 | 0x105D))),
        "bytech" => Box::new(Bytech::default()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wooting_v2_entries() {
        // W (0x1A) at 512/1023, then a terminator
        let d = [0, 0x1A, 0b00_0000_00, 128, 0, 0, 0, 0];
        let (k, _) = WootingV2.input(0, &d);
        let k = k.unwrap();
        assert!((k[&0x1A] - 512.0 / 1023.0).abs() < 1e-9);
        assert_eq!(k.len(), 1);
    }

    #[test]
    fn wooting_v1_entries() {
        let d = [0x00, 0x1A, 255, 0x00, 0x04, 51, 0, 0, 0];
        let k = WootingV1.input(0, &d).0.unwrap();
        assert_eq!((k[&0x1A], (k[&0x04] * 100.0).round()), (1.0, 20.0));
    }

    #[test]
    fn razer_reports() {
        let k = Razer { report_id: 7 }.input(7, &[0x12, 255, 0x1F, 0, 0]).0.unwrap(); // W full, A at 0
        assert_eq!((k[&0x1A], k[&0x04]), (1.0, 0.0));
        assert!(Razer { report_id: 7 }.input(1, &[0x12, 255]).0.is_none(), "other reports ignored");
        let k = Razer { report_id: 11 }.input(11, &[0x12, 128, 9, 0x1F, 255, 9, 0]).0.unwrap();
        assert_eq!(k.len(), 2);
    }

    #[test]
    fn a0_formats() {
        // class, scancode, old travel, travel, ..., stroke
        let rec = |class: u8, hi: u8, lo: u8, travel: u16, stroke: u16| {
            let mut r = vec![0u8; 64];
            (r[0], r[1], r[2], r[3]) = (0xA0, class, hi, lo);
            (r[4], r[5]) = (0xFF, 0xFF);
            r[6..8].copy_from_slice(&travel.to_be_bytes());
            r[14..16].copy_from_slice(&stroke.to_be_bytes());
            r
        };
        let one = |pid: u16, r: Vec<u8>| Nuphy::new(pid).input(0, &r).0;
        assert_eq!(one(0xFB3E, rec(0x10, 0, 0x1A, 200, 0)).unwrap(), Keys::from([(0x1A, 0.5)]));
        assert_eq!(one(0xFB3E, rec(0xF0, 0xFF, 2, 400, 0)).unwrap(), Keys::from([(0x403, 1.0)]));
        assert!(one(0xFB3E, rec(3, 0, 0x1A, 200, 0)).is_none()); // its settings reply
        assert_eq!(one(0x9054, rec(0x10, 2, 0, 180, 365)).unwrap(), Keys::from([(0xE1, 0.5)]));
        assert!(one(0x9054, rec(0x10, 0, 4, 180, 5)).is_none());
        assert_eq!(one(0xBA49, rec(0x10, 0, 0xC0, 360, 365)).unwrap(), Keys::from([(0x46, 1.0)]));
        assert_eq!(one(0xFB3A, rec(0x10, 0, 4, 175, 350)).unwrap(), Keys::from([(4, 0.5)]));
        assert!(one(0xFB52, rec(0x10, 0, 4, 351, 350)).is_none());
        assert_eq!(one(0x6120, rec(0x10, 0, 4, 165, 330)).unwrap(), Keys::from([(4, 0.5)]));
        // A1 releases everything on a DrunkDeer
        let mut p = Nuphy::new(0xFB3E);
        p.input(0, &rec(0x10, 0, 0x1A, 200, 0));
        assert_eq!(p.input(0, &[0xA1; 64]).0, Some(Keys::new()));
    }

    #[test]
    fn drunkdeer_ultra_wide_answers() {
        let mut p = DrunkDeer::new(0x2387);
        p.start();
        let (_, o) = p.input(4, &[0xA0, 2, 0, 0, 11, 4, 4, 0, 1]);
        assert_eq!(o[0].data[..3], [0xFD, 3, 1]);
        assert_eq!(p.identity().as_deref(), Some("DrunkDeer A75 Ultra"));
        let part = |n: u8, at: &[(usize, u16)]| {
            let mut d = vec![0u8; 63];
            (d[0], d[1], d[2]) = (0xFD, 6, n);
            for &(i, v) in at {
                d[3 + i * 2..5 + i * 2].copy_from_slice(&v.to_le_bytes());
            }
            d
        };
        // W is position 44: part 1, value 14; noise under 40 is ignored
        for n in 0..4 {
            assert!(p.input(4, &part(n, if n == 1 { &[(14, 330), (15, 39)] } else { &[] })).0.is_none());
        }
        assert_eq!(p.input(4, &part(4, &[])).0.unwrap(), Keys::from([(0x1A, 0.5)]));
        // a missing part: no frame, but it asks again
        p.input(4, &part(0, &[]));
        let (k, o) = p.input(4, &part(4, &[]));
        assert!(k.is_none() && o.len() == 1);
    }

    #[test]
    fn nuphy_tracks_changes() {
        // Air75 HE: travel out of 1600, big-endian at bytes 4-5
        let mut n = Nuphy::new(0x6120);
        let k = n.input(0, &[0xA0, 0, 0x00, 0x1A, 0x03, 0x20, 0, 0]).0.unwrap();
        assert_eq!(k[&0x1A], 0.5);
        let k = n.input(0, &[0xA0, 0, 0x02, 0x00, 0x06, 0x40, 0, 0]).0.unwrap(); // Left Shift
        assert_eq!(k[&0xE1], 1.0);
        let k = n.input(0, &[0xA0, 0, 0x00, 0x1A, 0, 0, 0, 0]).0.unwrap();
        assert!(!k.contains_key(&0x1A));
        // other NuPhy boards: out of 800; more than that is not a travel
        let mut n = Nuphy::new(0x0001);
        assert_eq!(n.input(0, &[0xA0, 0, 0xFF, 0x05, 0x01, 0x90, 0, 0]).0.unwrap()[&0x409], 0.5); // Fn
        assert!(n.input(0, &[0xA0, 0, 0x00, 0x04, 0x03, 0x21, 0, 0]).0.is_none());
        // A0 as the report ID
        assert_eq!(n.input(0xA0, &[0, 0x00, 0x04, 0x03, 0x20, 0, 0]).0.unwrap()[&0x04], 1.0);
    }

    #[test]
    fn drunkdeer_identity() {
        let mut p = DrunkDeer::new(0x2383);
        assert_eq!(p.start()[0].data[..2], [0xA0, 0x02]);
        let mut r = vec![0u8; 63];
        (r[0], r[1], r[4], r[5], r[6]) = (0xA0, 2, 11, 4, 3);
        assert_eq!(p.input(4, &r), (None, Vec::new()));
        assert_eq!(p.identity().as_deref(), Some("DrunkDeer A75 Pro"));
        // a G65 signature on the A75's product ID doesn't count
        assert_eq!(drunkdeer_model(&[0xA0, 2, 0, 0, 11, 2, 1], 0x2383), None);
    }

    #[test]
    fn nuphy_field75_v2_uses_its_own_travel() {
        let mut n = Nuphy::new(0x6132);
        let mut r = [0u8; 16];
        // the usual field reads 7900, far past 800; travel 1.60 mm of 3.20 mm
        (r[0], r[3], r[4], r[5], r[7], r[14], r[15]) = (0xA0, 0x1A, 0x1E, 0xDC, 160, 0x01, 0x40);
        assert_eq!(n.input(0, &r).0.unwrap()[&0x1A], 0.5);
        r[7] = 0;
        assert!(n.input(0, &r).0.unwrap().is_empty());
    }

    #[test]
    fn drunkdeer_new_firmware_is_finer() {
        let depth = |sig: [u8; 3], fw: [u8; 2]| {
            let mut p = DrunkDeer::new(0x2383);
            p.input(4, &[0xA0, 2, 0, 0, sig[0], sig[1], sig[2], fw[0], fw[1]]);
            let mut d = vec![0u8; 63];
            (d[0], d[4 + 44]) = (0xB7, 20); // W
            p.input(4, &d);
            d[4 + 44] = 0;
            d[3] = 2;
            p.input(4, &d).0.unwrap()[&0x1A]
        };
        assert_eq!(depth([11, 4, 3], [16, 0]), 0.5); // A75 Pro, old firmware: 2.0 of 4.0 mm
        assert_eq!(depth([11, 4, 3], [17, 0]), 0.1); // 0.20 of 2.00 mm
        assert_eq!(depth([11, 4, 1], [4, 3]), 0.5); // A75, version 34
        assert_eq!(depth([11, 4, 1], [5, 3]), 0.1); // version 35
        assert_eq!(depth([1, 2, 3], [99, 0]), 0.5); // unknown model
    }

    #[test]
    fn drunkdeer_three_parts() {
        let mut p = DrunkDeer::default();
        let mut part = |n: u8, idx: usize, v: u8| {
            let mut d = vec![0u8; 63];
            d[3] = n;
            if v > 0 {
                d[4 + idx] = v;
            }
            p.input(0, &d)
        };
        assert!(part(0, 2 * 21 + 2 - 0, 20).0.is_none()); // W in part 0 (index 44)
        assert!(part(1, 0, 0).0.is_none());
        let (k, next) = part(2, 0, 0);
        assert_eq!(k.unwrap()[&0x1A], 0.5);
        assert_eq!(next[0].report_id, 4);
    }

    #[test]
    fn keychron_full_report_mode() {
        let mut p = Keychron::new(t::KEYCHRON_Q1_HE);
        assert_eq!(p.start()[0].data[..2], [0xA9, 0x01]);
        let mut hello = vec![0u8; 32];
        hello[31] = 0x45;
        let (_, next) = p.input(0, &hello);
        assert_eq!(next[0].data[..2], [0xA9, 0x31]);
        // W is row 2, column 2 -> index 32 -> part 1, slot 2
        let mut keys = None;
        for part in 0..4 {
            let mut d = vec![0u8; 32];
            if part == 1 {
                d[2 + 2] = 235;
            }
            keys = p.input(0, &d).0.or(keys);
        }
        assert_eq!(keys.unwrap()[&0x1A], 1.0);
    }

    #[test]
    fn keychron_single_key_polling() {
        let mut p = Keychron::new(t::KEYCHRON_K2_HE);
        p.start();
        let (_, next) = p.input(0, &[0u8; 32]); // no full report: poll key by key
        assert_eq!(next[0].data[..4], [0xA9, 0x30, 0, 0]);
    }

    #[test]
    fn madlions_four_at_a_time() {
        let mut p = MadLions::new(true);
        let mut d = vec![0u8; 32];
        // second key in the first group of four is "1" (0x1E): travel 175 of 350
        d[7 + 5 + 3] = 0;
        d[7 + 5 + 4] = 175;
        let (k, next) = p.input(0, &d);
        assert_eq!(k.unwrap()[&0x1E], 0.5);
        assert_eq!(next[0].data[6], 4, "next offset");
    }

    #[test]
    fn bytech_checksum_and_keys() {
        let poll = Bytech::poll();
        let sum: u32 = 9 + poll.data.iter().map(|&b| b as u32).sum::<u32>();
        assert_eq!(sum % 256, 255, "checksum makes the total 255 mod 256");
        let mut d = vec![0u8; 63];
        d[0] = 0x97;
        d[1] = 0x01;
        d[5] = 4;
        d[6..10].copy_from_slice(&[0, 30, 0, 200]); // W (bytech 30), distance 200
        let k = Bytech::default().input(9, &d).0.unwrap();
        assert!((k[&0x1A] - 200.0 / 355.0).abs() < 1e-9);
    }
}
