//! Radix rendering, time parsing/formatting and text column layout.
//!
//! All tick arithmetic is exact integer arithmetic: a tick is
//! `timescale.factor * 10^(timescale_unit_exponent)` femtoseconds, which is
//! represented in zeptoseconds (`factor * 10^(exp + 21)`) so that every
//! timescale GHDL/VCD/FST can express stays integral.

use anyhow::{Result, anyhow, bail};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use wellen::{Timescale, TimescaleUnit};

/// Output radix for bit-vector signals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Radix {
    Auto,
    Bin,
    Hex,
    Oct,
    Dec,
}

impl Radix {
    pub fn name(self) -> &'static str {
        match self {
            Radix::Auto => "auto",
            Radix::Bin => "bin",
            Radix::Hex => "hex",
            Radix::Oct => "oct",
            Radix::Dec => "dec",
        }
    }
}

/// Clock edge selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Edge {
    Posedge,
    Negedge,
    Both,
}

impl Edge {
    pub fn name(self) -> &'static str {
        match self {
            Edge::Posedge => "posedge",
            Edge::Negedge => "negedge",
            Edge::Both => "both",
        }
    }
}

/// How compared units (cycles or transfers) are chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AlignMode {
    Cycles,
    Transfers,
}

impl AlignMode {
    pub fn name(self) -> &'static str {
        match self {
            AlignMode::Cycles => "cycles",
            AlignMode::Transfers => "transfers",
        }
    }
}

/// Value comparison mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CmpMode {
    BitExact,
    Numeric,
}

impl CmpMode {
    pub fn name(self) -> &'static str {
        match self {
            CmpMode::BitExact => "bit-exact",
            CmpMode::Numeric => "numeric",
        }
    }
}

/// How an `x`/`z`-involved comparison is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum XMode {
    Mismatch,
    Wildcard,
}

impl XMode {
    pub fn name(self) -> &'static str {
        match self {
            XMode::Mismatch => "mismatch",
            XMode::Wildcard => "wildcard",
        }
    }
}

// ---------------------------------------------------------------------------
// time
// ---------------------------------------------------------------------------

const TIME_UNITS: [(&str, i8); 6] = [
    ("s", 0),
    ("ms", -3),
    ("us", -6),
    ("ns", -9),
    ("ps", -12),
    ("fs", -15),
];

fn zs_per_unit(exponent: i8) -> i128 {
    10i128.pow((exponent + 21) as u32)
}

/// Zeptoseconds per tick, or `None` when the file carries no usable timescale.
fn tick_zs(ts: Option<Timescale>) -> Option<i128> {
    let ts = ts?;
    let exp = ts.unit.to_exponent()?;
    Some(ts.factor as i128 * zs_per_unit(exp))
}

pub fn timscale_unit_name(unit: TimescaleUnit) -> &'static str {
    match unit {
        TimescaleUnit::ZeptoSeconds => "zs",
        TimescaleUnit::AttoSeconds => "as",
        TimescaleUnit::FemtoSeconds => "fs",
        TimescaleUnit::PicoSeconds => "ps",
        TimescaleUnit::NanoSeconds => "ns",
        TimescaleUnit::MicroSeconds => "us",
        TimescaleUnit::MilliSeconds => "ms",
        TimescaleUnit::Seconds => "s",
        TimescaleUnit::Unknown => "?",
    }
}

pub fn timescale_text(ts: Option<Timescale>) -> String {
    match ts {
        None => "unknown".to_string(),
        Some(ts) => format!("{}{}", ts.factor, timscale_unit_name(ts.unit)),
    }
}

/// The frequency of one tick as a re-usable text, for error messages.
fn tick_description(ts: Timescale) -> String {
    format!("{}{}", ts.factor, timscale_unit_name(ts.unit))
}

/// Parse `10ns` / `1200` into a tick count.
///
/// A bare integer is a tick count. `<N><unit>` is converted exactly; a
/// conversion that is not integral is an error (the tool never rounds times).
pub fn parse_time(s: &str, ts: Option<Timescale>) -> Result<u64> {
    let s = s.trim();
    if s.is_empty() {
        bail!("empty time");
    }
    if let Ok(ticks) = s.parse::<u64>() {
        return Ok(ticks);
    }
    let split = s.find(|c: char| !c.is_ascii_digit()).ok_or_else(|| {
        anyhow!("invalid time \"{s}\": expected <N><unit> (10ns) or a tick count")
    })?;
    if split == 0 {
        bail!("invalid time \"{s}\": expected <N><unit> (10ns) or a tick count");
    }
    let n: i128 = s[..split]
        .parse()
        .map_err(|_| anyhow!("invalid time \"{s}\": number too large"))?;
    let unit = &s[split..];
    let exp = TIME_UNITS
        .iter()
        .find(|(u, _)| *u == unit)
        .map(|(_, e)| *e)
        .ok_or_else(|| {
            anyhow!(
                "invalid time unit \"{unit}\" in \"{s}\": use one of {}",
                TIME_UNITS
                    .iter()
                    .map(|(u, _)| *u)
                    .collect::<Vec<_>>()
                    .join("|")
            )
        })?;
    let ts = ts.ok_or_else(|| anyhow!("file has no timescale; give times in ticks"))?;
    let per_tick =
        tick_zs(Some(ts)).ok_or_else(|| anyhow!("file has no timescale; give times in ticks"))?;
    let total = n * zs_per_unit(exp);
    if total % per_tick != 0 {
        bail!(
            "\"{s}\" is not an integral number of ticks (tick = {})",
            tick_description(ts)
        );
    }
    let ticks = total / per_tick;
    u64::try_from(ticks).map_err(|_| anyhow!("time \"{s}\" is out of range"))
}

/// Format a tick count using the largest time unit that divides exactly.
pub fn format_time(tick: u64, ts: Option<Timescale>) -> String {
    let Some(per_tick) = tick_zs(ts) else {
        return format!("{tick} ticks");
    };
    let total_zs = tick as i128 * per_tick;
    for (name, exp) in TIME_UNITS {
        let per_unit = zs_per_unit(exp);
        if total_zs % per_unit == 0 {
            return format!("{}{}", total_zs / per_unit, name);
        }
    }
    format!("{tick} ticks")
}

// ---------------------------------------------------------------------------
// bit-vector rendering
// ---------------------------------------------------------------------------

pub fn has_xz(bits: &str) -> bool {
    bits.chars().any(|c| matches!(c, 'x' | 'X' | 'z' | 'Z'))
}

fn group_digit(group: &[char], base: u32) -> char {
    if group.iter().all(|c| matches!(c, 'z' | 'Z')) {
        return 'z';
    }
    if group.iter().any(|c| matches!(c, 'x' | 'X' | 'z' | 'Z')) {
        return 'x';
    }
    let mut val: u32 = 0;
    for c in group {
        val = val * 2 + u32::from(*c == '1');
    }
    char::from_digit(val, base).unwrap_or('?')
}

fn group_from_lsb(bits: &str, group: usize, base: u32) -> String {
    let chars: Vec<char> = bits.chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(chars.len() / group + 1);
    let mut end = chars.len();
    while end > 0 {
        let start = end.saturating_sub(group);
        out.push(group_digit(&chars[start..end], base));
        end = start;
    }
    out.reverse();
    out.into_iter().collect()
}

/// Render a canonical MSB-first bit string in the requested radix.
pub fn render(bits: &str, radix: Radix, signed: bool) -> Result<String> {
    let width = bits.chars().count();
    let radix = match radix {
        Radix::Auto => {
            if width <= 1 {
                Radix::Bin
            } else {
                Radix::Hex
            }
        }
        other => other,
    };
    Ok(match radix {
        Radix::Bin | Radix::Auto => bits.to_string(),
        Radix::Hex => group_from_lsb(bits, 4, 16),
        Radix::Oct => group_from_lsb(bits, 3, 8),
        Radix::Dec => {
            if has_xz(bits) {
                "x".to_string()
            } else {
                BigInt::from_bits(bits, signed).to_string()
            }
        }
    })
}

/// Extract the `[msb:lsb]` part of a canonical MSB-first bit string.
pub fn slice_bits(bits: &str, msb: u32, lsb: u32) -> Result<String> {
    let width = bits.chars().count() as u32;
    if msb >= width {
        bail!("bit range [{msb}:{lsb}] is out of range for a {width}-bit signal");
    }
    let chars: Vec<char> = bits.chars().collect();
    let hi = width - 1 - msb;
    let lo = width - 1 - lsb;
    Ok(chars[hi as usize..=lo as usize].iter().collect())
}

/// Unsigned integer value of a canonical MSB-first bit string (`0` for x/z).
///
/// Only for widths <= 64: the high bits of a wider string are discarded.
pub fn bits_to_u64(bits: &str) -> u64 {
    let mut raw: u64 = 0;
    for c in bits.chars() {
        raw = (raw << 1) | u64::from(c == '1');
    }
    raw
}

// ---------------------------------------------------------------------------
// exact numerics (any width)
// ---------------------------------------------------------------------------

/// An integer of unbounded width, sign-magnitude: `(negative, magnitude)`.
///
/// Waveform values are arbitrary-width bit-vectors and numeric comparison,
/// deltas and `--max-delta` must stay exact at any width. A u64 (or i128)
/// cannot hold a 256-bit bus, so the magnitude is a big-endian base-2^32
/// vector. `Ord` orders by signed value, so `a < b` is exact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BigInt {
    negative: bool,
    /// Big-endian base-2^32 limbs, no high zero limbs (zero is empty).
    limbs: Vec<u32>,
}

impl BigInt {
    pub fn zero() -> BigInt {
        BigInt {
            negative: false,
            limbs: Vec::new(),
        }
    }

    pub fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    /// Interpret canonical MSB-first `bits` as a two's-complement value when
    /// `signed`, so an 8-bit `11111111` is -1; an unsigned value is its
    /// magnitude. `bits` is the full canonical string; its length is the width.
    ///
    /// `x`/`z` characters count as `0`, matching the previous
    /// `bits_to_u64` behaviour; callers handle unknowns before comparing.
    pub fn from_bits(bits: &str, signed: bool) -> BigInt {
        let chars: Vec<char> = bits.chars().collect();
        if chars.is_empty() {
            return BigInt::zero();
        }
        let neg = signed && chars[0] == '1';
        if !neg {
            return BigInt {
                negative: false,
                limbs: bits_to_limbs(
                    &chars
                        .iter()
                        .map(|c| u8::from(*c == '1'))
                        .collect::<Vec<_>>(),
                ),
            };
        }
        // two's complement magnitude is `~bits + 1`
        let mut carry = true;
        let mut mag: Vec<u8> = Vec::with_capacity(chars.len());
        for c in chars.iter().rev() {
            let bit = if *c == '1' { 0u8 } else { 1u8 };
            let v = bit + u8::from(carry);
            mag.push(v & 1);
            carry = v > 1;
        }
        mag.reverse();
        BigInt {
            negative: true,
            limbs: bits_to_limbs(&mag),
        }
    }

    pub fn from_i128(value: i128) -> BigInt {
        let neg = value < 0;
        let mut mag = value.unsigned_abs();
        let mut limbs = Vec::new();
        while mag > 0 {
            limbs.push((mag & 0xffff_ffff) as u32);
            mag >>= 32;
        }
        limbs.reverse();
        BigInt {
            negative: neg,
            limbs,
        }
    }

    pub fn to_i128(&self) -> Option<i128> {
        if self.limbs.len() > 4 {
            return None;
        }
        let mut mag: u128 = 0;
        for limb in &self.limbs {
            mag = (mag << 32) | u128::from(*limb);
        }
        if self.negative {
            // i128::MIN has magnitude 2^127, one past i128::MAX
            if mag == 1u128 << 127 {
                return Some(i128::MIN);
            }
            i128::try_from(mag).ok().map(|m| -m)
        } else {
            i128::try_from(mag).ok()
        }
    }

    pub fn is_negative(&self) -> bool {
        self.negative && !self.is_zero()
    }

    /// `self - other`, exact.
    pub fn sub(&self, other: &BigInt) -> BigInt {
        add_mag(self, other, true)
    }

    /// `self + other`, exact.
    pub fn add(&self, other: &BigInt) -> BigInt {
        add_mag(self, other, false)
    }

    pub fn abs(&self) -> BigInt {
        BigInt {
            negative: false,
            limbs: self.limbs.clone(),
        }
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let (a_neg, b_neg) = (self.is_negative(), other.is_negative());
        match (a_neg, b_neg) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => mag_cmp(&other.limbs, &self.limbs),
            (false, false) => mag_cmp(&self.limbs, &other.limbs),
        }
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Display for BigInt {
    /// Exact decimal text, at any width.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_negative() {
            f.write_str("-")?;
        }
        f.write_str(&to_decimal(&self.limbs))
    }
}

/// Decimal digits of an unsigned base-2^32 magnitude.
fn to_decimal(limbs: &[u32]) -> String {
    if limbs.is_empty() {
        return "0".to_string();
    }
    const BASE: u64 = 1_000_000_000;
    let mut digits: Vec<u64> = limbs.iter().map(|l| u64::from(*l)).collect();
    let mut chunks: Vec<u64> = Vec::new();
    while !digits.is_empty() {
        let mut rem: u64 = 0;
        for d in digits.iter_mut() {
            let cur = (rem << 32) | *d;
            *d = cur / BASE;
            rem = cur % BASE;
        }
        chunks.push(rem);
        while digits.first() == Some(&0) {
            digits.remove(0);
        }
    }
    let mut out = chunks.pop().unwrap_or(0).to_string();
    while let Some(chunk) = chunks.pop() {
        out.push_str(&format!("{chunk:09}"));
    }
    out
}

// ---------------------------------------------------------------------------
// bit grouping helpers
// ---------------------------------------------------------------------------

/// Group an MSB-first bit vector into big-endian base-2^32 limbs with the
/// high zero limbs dropped.
fn bits_to_limbs(bits: &[u8]) -> Vec<u32> {
    let mut limbs = Vec::with_capacity(bits.len().div_ceil(32));
    let mut idx = bits.len();
    while idx > 0 {
        let lo = idx.saturating_sub(32);
        let mut limb: u32 = 0;
        for b in &bits[lo..idx] {
            limb = (limb << 1) | u32::from(*b);
        }
        limbs.push(limb);
        idx = lo;
    }
    limbs.reverse();
    trim(limbs)
}

/// Signed addition (`subtract` flips `other`'s sign) on sign-magnitude limbs.
fn add_mag(a: &BigInt, b: &BigInt, subtract: bool) -> BigInt {
    let b_neg = b.negative ^ subtract;
    if a.is_zero() && !b.is_zero() {
        return BigInt {
            negative: b_neg,
            limbs: b.limbs.clone(),
        };
    }
    let a_neg = a.negative;
    if a_neg == b_neg {
        return BigInt {
            negative: a_neg,
            limbs: mag_add(&a.limbs, &b.limbs),
        };
    }
    // opposite signs: subtract the smaller magnitude from the larger
    let (big, small, neg) = match mag_cmp(&a.limbs, &b.limbs) {
        std::cmp::Ordering::Less => (&b.limbs, &a.limbs, b_neg),
        _ => (&a.limbs, &b.limbs, a_neg),
    };
    let limbs = mag_sub(big, small);
    BigInt {
        negative: !limbs.is_empty() && neg,
        limbs: trim(limbs),
    }
}

fn trim(mut limbs: Vec<u32>) -> Vec<u32> {
    while limbs.first() == Some(&0) {
        limbs.remove(0);
    }
    limbs
}

fn mag_cmp(a: &[u32], b: &[u32]) -> std::cmp::Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn mag_add(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len().max(b.len()) + 1);
    let mut carry: u64 = 0;
    for i in 0..a.len().max(b.len()) {
        let x = a
            .len()
            .checked_sub(i + 1)
            .map(|j| u64::from(a[j]))
            .unwrap_or(0);
        let y = b
            .len()
            .checked_sub(i + 1)
            .map(|j| u64::from(b[j]))
            .unwrap_or(0);
        let sum = x + y + carry;
        out.push((sum & 0xffff_ffff) as u32);
        carry = sum >> 32;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    out.reverse();
    out
}

/// `a - b` for `a >= b` (both unsigned magnitudes).
fn mag_sub(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow: i64 = 0;
    for i in 0..a.len() {
        let x = i64::from(a[a.len() - 1 - i]);
        let y = b
            .len()
            .checked_sub(i + 1)
            .map(|j| i64::from(b[j]))
            .unwrap_or(0);
        let mut d = x - y - borrow;
        if d < 0 {
            d += 1i64 << 32;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out.push(d as u32);
    }
    out.reverse();
    trim(out)
}

// ---------------------------------------------------------------------------
// text tables
// ---------------------------------------------------------------------------

fn display_len(s: &str) -> usize {
    s.chars().count()
}

/// Left-aligned columns, single-space separated, trailing blanks trimmed.
pub fn format_table(columns: &[String], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = columns.iter().map(|c| display_len(c)).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < widths.len() {
                widths[i] = widths[i].max(display_len(cell));
            }
        }
    }
    let mut out = String::new();
    let emit = |cells: &[String], out: &mut String| {
        let mut line = String::new();
        for (i, cell) in cells.iter().enumerate() {
            if i > 0 {
                line.push(' ');
            }
            line.push_str(cell);
            if i + 1 < cells.len() {
                for _ in display_len(cell)..widths[i] {
                    line.push(' ');
                }
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    };
    emit(columns, &mut out);
    for row in rows {
        emit(row, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(factor: u32, unit: TimescaleUnit) -> Option<Timescale> {
        Some(Timescale::new(factor, unit))
    }

    #[test]
    fn parse_time_ticks_and_units() {
        let ns1 = ts(1, TimescaleUnit::NanoSeconds);
        assert_eq!(parse_time("1200", ns1).unwrap(), 1200);
        assert_eq!(parse_time("10ns", ns1).unwrap(), 10);
        assert_eq!(parse_time("1us", ns1).unwrap(), 1000);
        assert_eq!(parse_time("5s", ns1).unwrap(), 5_000_000_000);
        assert!(parse_time("7ps", ns1).is_err());

        let fs1 = ts(1, TimescaleUnit::FemtoSeconds);
        assert_eq!(parse_time("25ns", fs1).unwrap(), 25_000_000);

        let ps10 = ts(10, TimescaleUnit::PicoSeconds);
        assert_eq!(parse_time("1ns", ps10).unwrap(), 100);
        assert!(parse_time("1ps", ps10).is_err());

        assert!(parse_time("10ns", None).is_err());
        assert_eq!(parse_time("42", None).unwrap(), 42);
        assert!(parse_time("10zz", ns1).is_err());
    }

    #[test]
    fn format_time_exact() {
        let ns1 = ts(1, TimescaleUnit::NanoSeconds);
        assert_eq!(format_time(135, ns1), "135ns");
        assert_eq!(format_time(1000, ns1), "1us");
        assert_eq!(format_time(0, ns1), "0s");
        assert_eq!(format_time(7, None), "7 ticks");
        let ps10 = ts(10, TimescaleUnit::PicoSeconds);
        assert_eq!(format_time(100, ps10), "1ns");
        assert_eq!(format_time(1, ps10), "10ps");
    }

    #[test]
    fn render_radices() {
        assert_eq!(render("11111101", Radix::Bin, false).unwrap(), "11111101");
        assert_eq!(render("11111101", Radix::Dec, false).unwrap(), "253");
        assert_eq!(render("11111101", Radix::Dec, true).unwrap(), "-3");
        assert_eq!(render("11111101", Radix::Hex, false).unwrap(), "fd");
        assert_eq!(render("11111101", Radix::Auto, false).unwrap(), "fd");
        assert_eq!(render("0", Radix::Auto, false).unwrap(), "0");
        // partial top group uses only its own bits
        assert_eq!(
            render("1_0001".replace('_', "").as_str(), Radix::Hex, false).unwrap(),
            "11"
        );
        assert_eq!(render("101", Radix::Hex, false).unwrap(), "5");
        assert_eq!(render("101", Radix::Oct, false).unwrap(), "5");
        assert_eq!(render("1010", Radix::Oct, false).unwrap(), "12");
        assert_eq!(render("1xz0", Radix::Hex, false).unwrap(), "x");
        assert_eq!(render("zzzz", Radix::Hex, false).unwrap(), "z");
        assert_eq!(render("x000", Radix::Hex, false).unwrap(), "x");
        // groups are rendered independently: "11" -> 3, "11z0" -> x
        assert_eq!(render("1111z0", Radix::Hex, false).unwrap(), "3x");
        assert_eq!(render("1x0", Radix::Dec, false).unwrap(), "x");
        // dec is exact at any width now
        let wide = "1".repeat(65);
        assert_eq!(
            render(&wide, Radix::Dec, false).unwrap(),
            ((1u128 << 65) - 1).to_string()
        );
        assert!(render(&wide, Radix::Hex, false).is_ok());
        let two64 = format!("1{}", "0".repeat(64));
        assert_eq!(
            render(&two64, Radix::Dec, false).unwrap(),
            "18446744073709551616"
        );
        // signed: a 128-bit all-ones is -1
        let ones128 = "1".repeat(128);
        assert_eq!(render(&ones128, Radix::Dec, true).unwrap(), "-1");
        assert_eq!(
            render(&ones128, Radix::Dec, false).unwrap(),
            u128::MAX.to_string()
        );
    }

    #[test]
    fn bigint_parses_any_width() {
        assert_eq!(BigInt::from_bits("0", false).to_i128(), Some(0));
        assert_eq!(BigInt::from_bits("11111111", false).to_i128(), Some(255));
        assert_eq!(BigInt::from_bits("11111111", true).to_i128(), Some(-1));
        assert_eq!(BigInt::from_bits("11111101", true).to_i128(), Some(-3));
        // a 128-bit value above bit 63 stays exact
        let wide = format!("{:0128b}", 1u128 << 100); // 2^100
        assert_eq!(
            BigInt::from_bits(&wide, false).to_i128(),
            Some(1i128 << 100)
        );
        // 2^127 does not fit a positive i128, and is not truncated either
        let top = format!("1{}", "0".repeat(127));
        assert_eq!(BigInt::from_bits(&top, false).to_i128(), None);
        // ... but as a signed 128-bit value it is i128::MIN
        assert_eq!(BigInt::from_bits(&top, true).to_i128(), Some(i128::MIN));
        // 256 bits: cannot fit i128, but ordering and deltas are exact
        let big = format!("1{}", "0".repeat(255));
        let small = "1";
        let a = BigInt::from_bits(&big, false);
        let b = BigInt::from_bits(small, false);
        assert_eq!(a.to_i128(), None);
        assert!(a > b);
        let diff = a.sub(&b);
        assert!(!diff.is_zero());
        assert!(diff > b);
        // 2^255 - 1 renders exactly in decimal
        let expected = {
            let big = String::from_utf8_lossy(&[0u8; 0]).to_string();
            let _ = big;
            "57896044618658097711785492504343953926634992332820282019728792003956564819967"
        };
        assert_eq!(diff.to_string(), expected);
    }

    #[test]
    fn bigint_signed_arithmetic() {
        let a = BigInt::from_bits("00000101", false); // 5
        let b = BigInt::from_bits("00000011", false); // 3
        assert_eq!(a.sub(&b).to_i128(), Some(2));
        assert_eq!(b.sub(&a).to_i128(), Some(-2));
        assert_eq!(a.add(&b).to_i128(), Some(8));
        let m1 = BigInt::from_bits("11111111", true); // -1
        let one = BigInt::from_bits("00000001", false);
        assert_eq!(m1.add(&one).to_i128(), Some(0));
        assert_eq!(m1.sub(&one).to_i128(), Some(-2));
        assert_eq!(one.sub(&m1).to_i128(), Some(2));
        // no negative zero
        assert!(!m1.add(&one).is_negative());
        assert_eq!(BigInt::zero().to_i128(), Some(0));
    }

    #[test]
    fn bits_to_u64_helpers() {
        assert_eq!(slice_bits("10110100", 7, 4).unwrap(), "1011");
        assert_eq!(slice_bits("10110100", 3, 0).unwrap(), "0100");
        assert_eq!(slice_bits("10110100", 2, 2).unwrap(), "1");
        assert!(slice_bits("101", 3, 0).is_err());
        assert_eq!(bits_to_u64("000101101"), 45);
    }

    #[test]
    fn table_layout() {
        let cols = vec!["cycle".to_string(), "sum".to_string()];
        let rows = vec![
            vec!["0".to_string(), "4".to_string()],
            vec!["13".to_string(), "56".to_string()],
        ];
        assert_eq!(format_table(&cols, &rows), "cycle sum\n0     4\n13    56\n");
    }
}
