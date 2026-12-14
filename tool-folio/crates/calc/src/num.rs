// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Bounded exact decimal: an `i128` mantissa over a power of ten, no float anywhere.

use crate::CalcError;
use std::cmp::Ordering;

/// Largest number of fractional digits a [`Num`] keeps (a power of ten that fits an `i128`).
pub const MAX_SCALE: u32 = 38;

/// Significant digits Excel keeps; inexact results are compared at this many digits.
pub const EXCEL_DIGITS: u32 = 15;

/// How a rounding step treats the dropped digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Half away from zero (Excel `ROUND`).
    HalfAway,
    /// Toward zero (Excel `ROUNDDOWN`).
    Down,
}

/// Outcome of an integer power.
pub(crate) enum PowOut {
    /// The power.
    Value(Num),
    /// Zero to a negative power.
    DivZero,
    /// Zero to the zeroth power.
    NumErr,
}

/// A decimal `mantissa / 10^scale`, normalised (no trailing fractional zeros, zero has scale 0).
///
/// The mantissa is an `i128`, so about 38 significant digits; every operation that cannot fit
/// returns [`CalcError::Overflow`] instead of wrapping. When digits had to be dropped (a quotient
/// that does not terminate, a product with more than [`MAX_SCALE`] fractional digits, a rescale to
/// fit) the result is rounded half away from zero and [`Num::inexact`] is set; the flag survives
/// further arithmetic.
#[derive(Clone, Copy, Debug)]
pub struct Num {
    m: i128,
    s: u32,
    inexact: bool,
}

impl PartialEq for Num {
    fn eq(&self, other: &Self) -> bool {
        self.cmp_value(other) == Ordering::Equal
    }
}

fn pow10(n: u32) -> Result<i128, CalcError> {
    10_i128.checked_pow(n).ok_or(CalcError::Overflow(
        "power of ten outside the decimal range",
    ))
}

/// Divide `m` by `d` (positive) rounding as `mode`; the flag says digits were dropped.
fn div_round(m: i128, d: i128, mode: Mode) -> (i128, bool) {
    let q = m.checked_div(d).unwrap_or(0);
    let r = m.checked_rem(d).unwrap_or(0);
    if r == 0 {
        return (q, false);
    }
    let up = mode == Mode::HalfAway
        && r.unsigned_abs() >= d.unsigned_abs().saturating_sub(r.unsigned_abs());
    if !up {
        return (q, true);
    }
    let step = if m < 0 { -1 } else { 1 };
    (q.saturating_add(step), true)
}

impl Num {
    /// Zero.
    pub(crate) const ZERO: Num = Num {
        m: 0,
        s: 0,
        inexact: false,
    };

    /// An integer.
    pub(crate) fn from_i128(m: i128) -> Num {
        Num {
            m,
            s: 0,
            inexact: false,
        }
    }

    /// Build from mantissa and scale, normalising and clamping the scale.
    pub(crate) fn make(m: i128, s: u32, inexact: bool) -> Num {
        let (mut m, mut s, mut inexact) = (m, s, inexact);
        while s > MAX_SCALE {
            let drop = s.saturating_sub(MAX_SCALE).min(MAX_SCALE);
            let d = pow10(drop).unwrap_or(1);
            let (q, lost) = div_round(m, d, Mode::HalfAway);
            m = q;
            s = s.saturating_sub(drop);
            inexact |= lost;
        }
        while s > 0 && m.checked_rem(10) == Some(0) {
            m = m.checked_div(10).unwrap_or(0);
            s = s.saturating_sub(1);
        }
        if m == 0 {
            s = 0;
        }
        Num { m, s, inexact }
    }

    /// Did any digit get dropped on the way to this value?
    #[must_use]
    pub fn inexact(&self) -> bool {
        self.inexact
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.m == 0
    }

    /// The same value flagged exact (used when a caller asserts it).
    pub(crate) fn with_inexact(mut self, flag: bool) -> Num {
        self.inexact |= flag;
        self
    }

    /// Parse plain decimal text: `[-+]digits[.digits][(e|E)[-+]digits]`, no spaces.
    pub(crate) fn parse(text: &str) -> Result<Option<Num>, CalcError> {
        let (neg, body) = match text.strip_prefix('-') {
            Some(b) => (true, b),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let (mant, exp) = match body.find(['e', 'E']) {
            Some(i) => (body.get(..i).unwrap_or(""), body.get(i.saturating_add(1)..)),
            None => (body, None),
        };
        let (int, frac) = mant.split_once('.').unwrap_or((mant, ""));
        let digits_ok = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
        if !digits_ok(int) || !digits_ok(frac) || (int.is_empty() && frac.is_empty()) {
            return Ok(None);
        }
        let exp: i64 = match exp {
            None => 0,
            Some(e) => {
                let (eneg, ed) = match e.strip_prefix('-') {
                    Some(r) => (true, r),
                    None => (false, e.strip_prefix('+').unwrap_or(e)),
                };
                if ed.is_empty() || !ed.bytes().all(|b| b.is_ascii_digit()) {
                    return Ok(None);
                }
                let v = ed.parse::<i64>().unwrap_or(4000).min(4000);
                if eneg {
                    v.checked_neg().unwrap_or(0)
                } else {
                    v
                }
            }
        };
        let mut m: i128 = 0;
        for b in int.bytes().chain(frac.bytes()) {
            m = m
                .checked_mul(10)
                .and_then(|v| v.checked_add(i128::from(b.wrapping_sub(b'0'))))
                .ok_or(CalcError::Overflow("number has too many digits"))?;
        }
        let scale = i64::try_from(frac.len())
            .unwrap_or(i64::MAX)
            .saturating_sub(exp);
        let n = Self::from_scaled(m, scale)?;
        Ok(Some(if neg { n.neg()? } else { n }))
    }

    /// `m * 10^-scale` for any signed scale.
    fn from_scaled(m: i128, scale: i64) -> Result<Num, CalcError> {
        if m == 0 {
            return Ok(Num::ZERO);
        }
        if scale <= 0 {
            let up = u32::try_from(scale.unsigned_abs()).unwrap_or(u32::MAX);
            let f = pow10(up)?;
            let v = m
                .checked_mul(f)
                .ok_or(CalcError::Overflow("number outside the decimal range"))?;
            return Ok(Num::make(v, 0, false));
        }
        if scale > 80 {
            return Ok(Num::make(0, 0, true));
        }
        let s = u32::try_from(scale).unwrap_or(80);
        Ok(Num::make(m, s, false))
    }

    /// Negation.
    pub(crate) fn neg(self) -> Result<Num, CalcError> {
        let m = self
            .m
            .checked_neg()
            .ok_or(CalcError::Overflow("negation outside the decimal range"))?;
        Ok(Num { m, ..self })
    }

    /// Absolute value.
    pub(crate) fn abs(self) -> Result<Num, CalcError> {
        if self.m < 0 {
            self.neg()
        } else {
            Ok(self)
        }
    }

    /// Bring both to a common scale. If scaling up overflows, the finer operand loses digits
    /// (rounded half away, flagged) until the pair fits.
    fn align(a: Num, b: Num) -> Result<(i128, i128, u32, bool), CalcError> {
        let (mut a, mut b) = (a, b);
        let mut lost = a.inexact || b.inexact;
        for _ in 0..=MAX_SCALE {
            let target = a.s.max(b.s);
            let lift = |n: Num| -> Option<i128> {
                n.m.checked_mul(10_i128.checked_pow(target.saturating_sub(n.s))?)
            };
            if let (Some(x), Some(y)) = (lift(a), lift(b)) {
                return Ok((x, y, target, lost));
            }
            let fine = if a.s >= b.s { &mut a } else { &mut b };
            let (q, _) = div_round(fine.m, 10, Mode::HalfAway);
            fine.m = q;
            fine.s = fine.s.saturating_sub(1);
            lost = true;
        }
        Err(CalcError::Overflow("sum outside the decimal range"))
    }

    /// Sum.
    pub(crate) fn add(self, other: Num) -> Result<Num, CalcError> {
        let (lhs, rhs, scale, lost) = Self::align(self, other)?;
        let m = lhs
            .checked_add(rhs)
            .ok_or(CalcError::Overflow("sum outside the decimal range"))?;
        Ok(Num::make(m, scale, lost))
    }

    /// Difference.
    pub(crate) fn sub(self, other: Num) -> Result<Num, CalcError> {
        self.add(other.neg()?)
    }

    /// Product. Fractional digits beyond [`MAX_SCALE`] are rounded (flagged); a mantissa that
    /// does not fit is first thinned by dropping fractional digits (flagged), then it is an error.
    pub(crate) fn mul(self, other: Num) -> Result<Num, CalcError> {
        let (mut a, mut b) = (self, other);
        let mut lost = false;
        loop {
            if let Some(m) = a.m.checked_mul(b.m) {
                let s = a.s.saturating_add(b.s);
                return Ok(Num::make(m, s, lost || a.inexact || b.inexact));
            }
            let coarse = if a.s >= b.s { &mut a } else { &mut b };
            if coarse.s == 0 {
                return Err(CalcError::Overflow("product outside the decimal range"));
            }
            let (q, l) = div_round(coarse.m, 10, Mode::HalfAway);
            coarse.m = q;
            coarse.s = coarse.s.saturating_sub(1);
            coarse.inexact |= l;
            lost = true;
        }
    }

    /// Quotient, or `None` for division by zero. Long division to 30 significant digits; a
    /// quotient that does not terminate by then is rounded half away and flagged.
    pub(crate) fn div(self, other: Num) -> Result<Option<Num>, CalcError> {
        if other.m == 0 {
            return Ok(None);
        }
        let neg = (self.m < 0) != (other.m < 0);
        let (mut n, mut d) = (self.m.unsigned_abs(), other.m.unsigned_abs());
        let mut inexact = self.inexact || other.inexact;
        // `r * 10` must not overflow: thin both operands (the ratio is unchanged) until the
        // divisor is below `u128::MAX / 10`, rounding half up and flagging dropped digits.
        while d > u128::MAX.checked_div(10).unwrap_or(0) {
            let (qn, rn) = (
                n.checked_div(10).unwrap_or(0),
                n.checked_rem(10).unwrap_or(0),
            );
            let (qd, rd) = (
                d.checked_div(10).unwrap_or(0),
                d.checked_rem(10).unwrap_or(0),
            );
            inexact |= rn != 0 || rd != 0;
            n = qn.saturating_add(u128::from(rn >= 5));
            d = qd.saturating_add(u128::from(rd >= 5));
        }
        let mut q = n.checked_div(d).unwrap_or(0);
        let mut r = n.checked_rem(d).unwrap_or(0);
        let mut frac = 0_u32;
        let mut sig = digits(q);
        while r != 0 && sig < 30 && frac < 76 {
            let next = r.checked_mul(10);
            let (Some(r10), Some(q10)) = (next, q.checked_mul(10)) else {
                break;
            };
            let dig = r10.checked_div(d).unwrap_or(0);
            q = q10.saturating_add(dig);
            r = r10.checked_rem(d).unwrap_or(0);
            frac = frac.saturating_add(1);
            if q != 0 {
                sig = digits(q);
            }
        }
        if r != 0 {
            inexact = true;
            if r >= d.saturating_sub(r) {
                q = q.saturating_add(1);
            }
        }
        let mant = i128::try_from(q)
            .map_err(|_| CalcError::Overflow("quotient outside the decimal range"))?;
        let mant = if neg {
            mant.checked_neg().unwrap_or(0)
        } else {
            mant
        };
        // value = mant / 10^frac * 10^(other.s - self.s)
        let scale = i64::from(frac)
            .saturating_add(i64::from(self.s))
            .saturating_sub(i64::from(other.s));
        let n = Self::from_scaled(mant, scale)?;
        Ok(Some(n.with_inexact(inexact)))
    }

    /// Integer power by repeated squaring (at most 128 steps).
    pub(crate) fn powi(self, e: i128) -> Result<PowOut, CalcError> {
        if e == 0 {
            return Ok(if self.m == 0 {
                PowOut::NumErr
            } else {
                PowOut::Value(Num::from_i128(1))
            });
        }
        let mut bits = e.unsigned_abs();
        let mut base = self;
        let mut acc = Num::from_i128(1);
        while bits > 0 {
            if bits & 1 == 1 {
                acc = acc.mul(base)?;
            }
            bits >>= 1;
            if bits > 0 {
                base = base.mul(base)?;
            }
        }
        if e > 0 {
            return Ok(PowOut::Value(acc));
        }
        Ok(match Num::from_i128(1).div(acc)? {
            Some(n) => PowOut::Value(n),
            None => PowOut::DivZero,
        })
    }

    /// The value as an integer when it is one.
    pub(crate) fn as_integer(&self) -> Option<i128> {
        (self.s == 0).then_some(self.m)
    }

    /// Truncate toward zero to an integer, clamped to `i64` range.
    pub(crate) fn trunc_i64(&self) -> i64 {
        let d = pow10(self.s).unwrap_or(1);
        let q = self.m.checked_div(d).unwrap_or(0);
        i64::try_from(q).unwrap_or(if q < 0 { i64::MIN } else { i64::MAX })
    }

    /// Round to `digits` decimal places (negative: to tens, hundreds, ...).
    pub(crate) fn round(self, digits: i64, mode: Mode) -> Result<Num, CalcError> {
        let digits = digits.clamp(-200, 200);
        let keep = i64::from(self.s).saturating_sub(digits);
        if keep <= 0 {
            return Ok(self);
        }
        let k = u32::try_from(keep).unwrap_or(u32::MAX);
        let q = if k > MAX_SCALE {
            0
        } else {
            div_round(self.m, pow10(k)?, mode).0
        };
        let out = if digits >= 0 {
            let s = u32::try_from(digits).unwrap_or(0);
            Num::make(q, s, self.inexact)
        } else {
            if q == 0 {
                return Ok(Num::ZERO.with_inexact(self.inexact));
            }
            let up = u32::try_from(digits.unsigned_abs()).unwrap_or(u32::MAX);
            let v = q.checked_mul(pow10(up)?).ok_or(CalcError::Overflow(
                "rounded value outside the decimal range",
            ))?;
            Num::make(v, 0, self.inexact)
        };
        Ok(out)
    }

    /// Round to `EXCEL_DIGITS` significant digits (what a cached value written by Excel holds).
    pub(crate) fn to_excel_precision(self) -> Num {
        let n = digits(self.m.unsigned_abs());
        if n <= EXCEL_DIGITS {
            return self;
        }
        let drop = n.saturating_sub(EXCEL_DIGITS);
        let keep = i64::from(self.s).saturating_sub(i64::from(drop));
        self.round(keep, Mode::HalfAway).unwrap_or(self)
    }

    /// Exact comparison of the two values.
    pub(crate) fn cmp_value(&self, other: &Num) -> Ordering {
        match (self.m.signum(), other.m.signum()) {
            (a, b) if a != b => return a.cmp(&b),
            (0, _) => return Ordering::Equal,
            _ => {}
        }
        let up = |n: &Num, to: u32| -> Option<i128> {
            n.m.checked_mul(10_i128.checked_pow(to.saturating_sub(n.s))?)
        };
        let target = self.s.max(other.s);
        match (up(self, target), up(other, target)) {
            (Some(x), Some(y)) => x.cmp(&y),
            // The side that does not fit when lifted is the larger in magnitude.
            (None, _) => ordering_by_sign(self.m < 0, Ordering::Greater),
            (_, None) => ordering_by_sign(other.m < 0, Ordering::Less),
        }
    }

    /// Plain decimal text with no exponent (`-12.5`, `0`).
    pub(crate) fn plain(&self) -> String {
        let neg = self.m < 0;
        let mut d = self.m.unsigned_abs().to_string();
        let s = usize::try_from(self.s).unwrap_or(0);
        if s > 0 {
            while d.len() <= s {
                d.insert(0, '0');
            }
            d.insert(d.len().saturating_sub(s), '.');
        }
        if neg {
            d.insert(0, '-');
        }
        d
    }

    /// Excel's general text for the value (15 significant digits, no exponent form). Magnitudes
    /// Excel writes in scientific form (at least 1E15 or below 1E-4) are not produced here.
    pub(crate) fn general_text(&self) -> Result<String, CalcError> {
        let r = self.to_excel_precision();
        let big = 10_u128
            .checked_pow(EXCEL_DIGITS.saturating_add(r.s))
            .is_some_and(|t| r.m.unsigned_abs() >= t);
        let small = r.m != 0 && r.cmp_abs_below_1e4();
        if big || small {
            return Err(CalcError::Unsupported(
                "number text in scientific form is not produced",
            ));
        }
        Ok(r.plain())
    }

    fn cmp_abs_below_1e4(&self) -> bool {
        // |value| < 0.0001  <=>  |m| * 10^4 < 10^s
        let lhs = self.m.unsigned_abs().saturating_mul(10_000);
        lhs < 10_u128.saturating_pow(self.s)
    }
}

fn ordering_by_sign(negative: bool, if_positive: Ordering) -> Ordering {
    if negative {
        if_positive.reverse()
    } else {
        if_positive
    }
}

/// Decimal digits in `n` (0 for 0).
fn digits(n: u128) -> u32 {
    if n == 0 {
        0
    } else {
        n.ilog10().saturating_add(1)
    }
}
