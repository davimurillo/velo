//! VELO Native Financial Decimal Engine (VELO-SPEC-004).
//!
//! Pure `#![no_std]` base-10 exact arithmetic with zero floating-point usage.
//! Shared as the single source of truth between the VELO compiler constant folder
//! and the VELO modular runtime.

#![no_std]

use core::cmp::Ordering;
use core::fmt;
use velo_rt_abi::AbiStatus;

/// Maximum supported decimal precision (38 base-10 digits, SQL DECIMAL(38, S) compatible).
pub const MAX_PRECISION: u8 = 38;

/// Maximum absolute mantissa value: `10^38 - 1`.
pub const MAX_MANTISSA_U128: u128 = 99_999_999_999_999_999_999_999_999_999_999_999_999;

/// Signed maximum mantissa value: `10^38 - 1`.
pub const MAX_MANTISSA: i128 = MAX_MANTISSA_U128 as i128;

/// Powers of 10 from `10^0` up to `10^38`.
pub const POW10_U128: [u128; 39] = {
    let mut table = [0u128; 39];
    table[0] = 1;
    let mut i = 1;
    while i < 39 {
        table[i] = table[i - 1] * 10;
        i += 1;
    }
    table
};

/// Mandatory financial rounding modes defined in VELO-SPEC-004.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoundingMode {
    HalfUp = 0,
    HalfEven = 1,
    Down = 2,
    Up = 3,
    Floor = 4,
    Ceiling = 5,
}

impl RoundingMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "HALF_UP" => Some(Self::HalfUp),
            "HALF_EVEN" => Some(Self::HalfEven),
            "DOWN" => Some(Self::Down),
            "UP" => Some(Self::Up),
            "FLOOR" => Some(Self::Floor),
            "CEILING" => Some(Self::Ceiling),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HalfUp => "HALF_UP",
            Self::HalfEven => "HALF_EVEN",
            Self::Down => "DOWN",
            Self::Up => "UP",
            Self::Floor => "FLOOR",
            Self::Ceiling => "CEILING",
        }
    }
}

/// Errors produced by exact decimal operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecimalError {
    Overflow,
    DivisionByZero,
    NonTerminatingDivision,
    InvalidScale,
    InvalidFormat,
    PrecisionExceeded,
    CurrencyMismatch,
}

impl DecimalError {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "Overflow" => Some(Self::Overflow),
            "DivisionByZero" => Some(Self::DivisionByZero),
            "NonTerminatingDivision" => Some(Self::NonTerminatingDivision),
            "InvalidScale" => Some(Self::InvalidScale),
            "InvalidFormat" => Some(Self::InvalidFormat),
            "PrecisionExceeded" => Some(Self::PrecisionExceeded),
            "CurrencyMismatch" => Some(Self::CurrencyMismatch),
            _ => None,
        }
    }

    pub const fn to_abi_status(self) -> AbiStatus {
        match self {
            Self::Overflow | Self::PrecisionExceeded => AbiStatus::Overflow,
            Self::DivisionByZero => AbiStatus::DivisionByZero,
            Self::NonTerminatingDivision => AbiStatus::NonTerminatingDivision,
            Self::InvalidScale => AbiStatus::InvalidScale,
            Self::InvalidFormat => AbiStatus::InvalidFormat,
            Self::CurrencyMismatch => AbiStatus::CurrencyMismatch,
        }
    }
}

/// Exact base-10 128-bit financial decimal: `value = mantissa * 10^(-scale)`.
///
/// Invariants:
/// - `mantissa.unsigned_abs() <= MAX_MANTISSA_U128` (`10^38 - 1`)
/// - `scale <= MAX_PRECISION` (`38`)
#[derive(Clone, Copy, Debug)]
pub struct Decimal {
    mantissa: i128,
    scale: u8,
}

impl Decimal {
    pub const ZERO: Self = Self {
        mantissa: 0,
        scale: 0,
    };

    pub const ONE: Self = Self {
        mantissa: 1,
        scale: 0,
    };

    /// Constructs a validated `Decimal` from raw signed mantissa and scale.
    pub const fn from_parts(mantissa: i128, scale: u8) -> Result<Self, DecimalError> {
        if scale > MAX_PRECISION {
            return Err(DecimalError::InvalidScale);
        }
        if mantissa.unsigned_abs() > MAX_MANTISSA_U128 {
            return Err(DecimalError::Overflow);
        }
        Ok(Self { mantissa, scale })
    }

    /// Exact conversion from `i64` with scale `0`.
    pub const fn from_i64(value: i64) -> Self {
        Self {
            mantissa: value as i128,
            scale: 0,
        }
    }

    /// Exact conversion from `u64` with scale `0`.
    pub const fn from_u64(value: u64) -> Self {
        Self {
            mantissa: value as i128,
            scale: 0,
        }
    }

    pub const fn mantissa(self) -> i128 {
        self.mantissa
    }

    pub const fn scale(self) -> u8 {
        self.scale
    }

    pub const fn is_zero(self) -> bool {
        self.mantissa == 0
    }

    pub const fn is_negative(self) -> bool {
        self.mantissa < 0
    }

    /// Returns the raw unsigned magnitude and sign flag (`true` if negative).
    pub const fn into_sign_magnitude(self) -> (bool, u128, u8) {
        (self.mantissa < 0, self.mantissa.unsigned_abs(), self.scale)
    }

    /// Exact negation (never overflows because `|MAX_MANTISSA| < |i128::MIN|`).
    pub const fn neg(self) -> Self {
        Self {
            mantissa: -self.mantissa,
            scale: self.scale,
        }
    }

    /// Parses an exact base-10 string (`[+-]?[0-9]+(\.[0-9]+)?([eE][+-]?[0-9]+)?`)
    /// without ever converting through floating-point arithmetic.
    pub fn parse_str(input: &str) -> Result<Self, DecimalError> {
        let bytes = input.as_bytes();
        if bytes.is_empty() {
            return Err(DecimalError::InvalidFormat);
        }

        let mut idx = 0usize;
        let negative = match bytes[idx] {
            b'-' => {
                idx += 1;
                true
            }
            b'+' => {
                idx += 1;
                false
            }
            _ => false,
        };

        if idx >= bytes.len() {
            return Err(DecimalError::InvalidFormat);
        }

        let mut seen_digit = false;
        let mut seen_dot = false;
        let mut frac_digits: i32 = 0;
        let mut mag = BigU512::ZERO;

        while idx < bytes.len() {
            let b = bytes[idx];
            if b.is_ascii_digit() {
                seen_digit = true;
                mag = mag
                    .checked_mul_u64(10)
                    .ok_or(DecimalError::Overflow)?
                    .checked_add_u64((b - b'0') as u64)
                    .ok_or(DecimalError::Overflow)?;
                if seen_dot {
                    frac_digits = frac_digits.checked_add(1).ok_or(DecimalError::Overflow)?;
                }
                idx += 1;
            } else if b == b'.' && !seen_dot {
                seen_dot = true;
                idx += 1;
            } else if b == b'e' || b == b'E' {
                idx += 1;
                break;
            } else {
                return Err(DecimalError::InvalidFormat);
            }
        }

        if !seen_digit {
            return Err(DecimalError::InvalidFormat);
        }

        let mut exp: i32 = 0;
        if idx < bytes.len() {
            let exp_neg = match bytes[idx] {
                b'-' => {
                    idx += 1;
                    true
                }
                b'+' => {
                    idx += 1;
                    false
                }
                _ => false,
            };
            if idx >= bytes.len() {
                return Err(DecimalError::InvalidFormat);
            }
            let mut exp_digits = false;
            while idx < bytes.len() {
                let b = bytes[idx];
                if !b.is_ascii_digit() {
                    return Err(DecimalError::InvalidFormat);
                }
                exp_digits = true;
                exp = exp
                    .checked_mul(10)
                    .and_then(|v| v.checked_add((b - b'0') as i32))
                    .ok_or(DecimalError::Overflow)?;
                idx += 1;
            }
            if !exp_digits {
                return Err(DecimalError::InvalidFormat);
            }
            if exp_neg {
                exp = -exp;
            }
        }

        let mut scale = frac_digits.checked_sub(exp).ok_or(DecimalError::Overflow)?;

        if mag.is_zero() {
            let final_scale = if scale <= 0 {
                0
            } else if scale <= MAX_PRECISION as i32 {
                scale as u8
            } else {
                MAX_PRECISION
            };
            return Ok(Self {
                mantissa: 0,
                scale: final_scale,
            });
        }

        // If scale is negative (e.g., 2.5e3 -> 2500), multiply by 10^(-scale)
        while scale < 0 {
            mag = mag.checked_mul_u64(10).ok_or(DecimalError::Overflow)?;
            scale += 1;
        }

        // Losslessly trim trailing fractional zeros only if needed to fit MAX_PRECISION / MAX_MANTISSA
        while scale > MAX_PRECISION as i32 || mag.to_u128().is_none_or(|v| v > MAX_MANTISSA_U128) {
            if scale > 0 {
                let (q, rem) = mag.div_rem_u64(10);
                if rem == 0 {
                    mag = q;
                    scale -= 1;
                    continue;
                }
            }
            return Err(DecimalError::Overflow);
        }

        let m_u128 = mag.to_u128().ok_or(DecimalError::Overflow)?;
        if m_u128 > MAX_MANTISSA_U128 {
            return Err(DecimalError::Overflow);
        }
        let signed = if negative {
            -(m_u128 as i128)
        } else {
            m_u128 as i128
        };
        Ok(Self {
            mantissa: signed,
            scale: scale as u8,
        })
    }

    /// Strips lossless trailing zeros after the decimal point.
    pub fn normalize(mut self) -> Self {
        if self.mantissa == 0 {
            return Self::ZERO;
        }
        while self.scale > 0 && self.mantissa % 10 == 0 {
            self.mantissa /= 10;
            self.scale -= 1;
        }
        self
    }

    /// Exact addition without silent precision loss.
    pub fn checked_add(self, rhs: Self) -> Result<Self, DecimalError> {
        if let Some((a, b, scale)) = align_fast(self, rhs)
            && let Some(m) = a.checked_add(b)
            && m.unsigned_abs() <= MAX_MANTISSA_U128
        {
            return Ok(Self { mantissa: m, scale });
        }
        // Exact BigU512 path: align at the larger scale without intermediate overflow, add, and
        // trim trailing zeros of the *result* only if it exceeds 38 digits. Operands are never
        // normalized first, so the result keeps `max(scale_a, scale_b)` whenever it fits (same
        // as the WASM runtime's `dec_add_sub`).
        signed_add_big(self, rhs, false)
    }

    /// Exact subtraction without silent precision loss.
    pub fn checked_sub(self, rhs: Self) -> Result<Self, DecimalError> {
        self.checked_add(rhs.neg())
    }

    /// Exact multiplication using fast `i128` path with 256-bit fallback (zero truncation).
    pub fn checked_mul(self, rhs: Self) -> Result<Self, DecimalError> {
        if self.mantissa == 0 || rhs.mantissa == 0 {
            let s = self.scale.saturating_add(rhs.scale).min(MAX_PRECISION);
            return Ok(Self {
                mantissa: 0,
                scale: s,
            });
        }

        // Fast path: fits directly in i128 within MAX_PRECISION & MAX_MANTISSA
        let fast_scale = (self.scale as u16) + (rhs.scale as u16);
        if fast_scale <= MAX_PRECISION as u16
            && let Some(prod) = self.mantissa.checked_mul(rhs.mantissa)
            && prod.unsigned_abs() <= MAX_MANTISSA_U128
        {
            return Ok(Self {
                mantissa: prod,
                scale: fast_scale as u8,
            });
        }

        let neg = (self.mantissa < 0) ^ (rhs.mantissa < 0);
        let mut prod = BigU512::mul_u128(self.mantissa.unsigned_abs(), rhs.mantissa.unsigned_abs());
        let mut scale = fast_scale;

        while scale > MAX_PRECISION as u16 || prod.to_u128().is_none_or(|v| v > MAX_MANTISSA_U128) {
            if scale > 0 {
                let (q, rem) = prod.div_rem_u64(10);
                if rem == 0 {
                    prod = q;
                    scale -= 1;
                    continue;
                }
            }
            return Err(DecimalError::Overflow);
        }

        let m_u128 = prod.to_u128().ok_or(DecimalError::Overflow)?;
        if m_u128 > MAX_MANTISSA_U128 {
            return Err(DecimalError::Overflow);
        }
        let mantissa = if neg {
            -(m_u128 as i128)
        } else {
            m_u128 as i128
        };
        Ok(Self {
            mantissa,
            scale: scale as u8,
        })
    }

    /// Exact base-10 division.
    ///
    /// Fails with `DecimalError::NonTerminatingDivision` if the exact base-10
    /// expansion does not terminate (e.g. `1 / 3`), `DivisionByZero` if `rhs == 0`,
    /// or `Overflow` if the exact terminating result requires more than 38 digits.
    pub fn checked_div_exact(self, rhs: Self) -> Result<Self, DecimalError> {
        if rhs.mantissa == 0 {
            return Err(DecimalError::DivisionByZero);
        }
        if self.mantissa == 0 {
            return Ok(Self::ZERO);
        }

        let neg = (self.mantissa < 0) ^ (rhs.mantissa < 0);
        let a_mag = self.mantissa.unsigned_abs();
        let b_mag = rhs.mantissa.unsigned_abs();

        // Check mathematically whether a_mag / b_mag terminates in base 10:
        // After dividing out gcd(a_mag, b_mag), the reduced denominator terminates in base 10
        // if and only if its only prime factors are 2 and 5.
        let g = gcd_u128(a_mag, b_mag);
        let reduced_num = a_mag / g;
        let reduced_den = b_mag / g;

        let mut check = reduced_den;
        let mut twos: u32 = 0;
        let mut fives: u32 = 0;
        while check % 2 == 0 {
            check /= 2;
            twos += 1;
        }
        while check % 5 == 0 {
            check /= 5;
            fives += 1;
        }
        if check != 1 {
            return Err(DecimalError::NonTerminatingDivision);
        }

        // Exact number of decimal shifts needed so reduced_den divides 10^k: k = max(twos, fives)
        let needed_frac = twos.max(fives);
        let mut num_big = BigU512::from_u128(reduced_num);
        let den_big = BigU512::from_u128(reduced_den);

        for _ in 0..needed_frac {
            num_big = num_big.checked_mul_u64(10).ok_or(DecimalError::Overflow)?;
        }

        let (mut q, rem) = num_big.div_rem(&den_big);
        debug_assert!(rem.is_zero());

        let mut scale: i32 = (self.scale as i32) - (rhs.scale as i32) + (needed_frac as i32);

        while scale < 0 {
            q = q.checked_mul_u64(10).ok_or(DecimalError::Overflow)?;
            scale += 1;
        }

        while scale > MAX_PRECISION as i32 || q.to_u128().is_none_or(|v| v > MAX_MANTISSA_U128) {
            if scale > 0 {
                let (nq, r) = q.div_rem_u64(10);
                if r == 0 {
                    q = nq;
                    scale -= 1;
                    continue;
                }
            }
            return Err(DecimalError::Overflow);
        }

        // Normalize extra trailing zeros added by needed_frac beyond original scale
        while scale > 0 {
            let (nq, r) = q.div_rem_u64(10);
            if r == 0 {
                q = nq;
                scale -= 1;
            } else {
                break;
            }
        }

        let m_u128 = q.to_u128().ok_or(DecimalError::Overflow)?;
        if m_u128 > MAX_MANTISSA_U128 {
            return Err(DecimalError::Overflow);
        }
        let mantissa = if neg {
            -(m_u128 as i128)
        } else {
            m_u128 as i128
        };
        Ok(Self {
            mantissa,
            scale: scale as u8,
        })
    }

    /// Division with explicit target scale and rounding mode (VELO-SPEC-004).
    pub fn checked_div_round(
        self,
        rhs: Self,
        target_scale: u8,
        mode: RoundingMode,
    ) -> Result<Self, DecimalError> {
        if target_scale > MAX_PRECISION {
            return Err(DecimalError::InvalidScale);
        }
        if rhs.mantissa == 0 {
            return Err(DecimalError::DivisionByZero);
        }
        if self.mantissa == 0 {
            return Ok(Self {
                mantissa: 0,
                scale: target_scale,
            });
        }

        let neg = (self.mantissa < 0) ^ (rhs.mantissa < 0);
        let a_mag = self.mantissa.unsigned_abs();
        let b_mag = rhs.mantissa.unsigned_abs();
        let shift: i32 = (target_scale as i32) + (rhs.scale as i32) - (self.scale as i32);

        // Exact u128 fast path (avoids BigU512 binary division when shifted operands fit in u128)
        let fast_pair: Option<(u128, u128)> = if (0..=38).contains(&shift) {
            a_mag
                .checked_mul(POW10_U128[shift as usize])
                .map(|n| (n, b_mag))
        } else if (-38..0).contains(&shift) {
            b_mag
                .checked_mul(POW10_U128[(-shift) as usize])
                .filter(|&d| d <= (u128::MAX / 2))
                .map(|d| (a_mag, d))
        } else {
            None
        };

        if let Some((num_u, den_u)) = fast_pair {
            let mut q = num_u.checked_div(den_u).ok_or(DecimalError::DivisionByZero)?;
            let rem = num_u.checked_rem(den_u).ok_or(DecimalError::DivisionByZero)?;
            if rem != 0 && should_round_up_u128(q, rem, den_u, neg, mode) {
                q = q.checked_add(1).ok_or(DecimalError::Overflow)?;
            }
            if q > MAX_MANTISSA_U128 {
                return Err(DecimalError::Overflow);
            }
            let mantissa = if q == 0 {
                0
            } else if neg {
                -(q as i128)
            } else {
                q as i128
            };
            return Ok(Self {
                mantissa,
                scale: target_scale,
            });
        }

        let mut num = BigU512::from_u128(a_mag);
        let mut den = BigU512::from_u128(b_mag);

        // Effective value we want scaled to integer units of 10^(-target_scale):
        // (a_mag / b_mag) * 10^(target_scale + rhs.scale - self.scale)
        if shift > 0 {
            for _ in 0..shift {
                num = num.checked_mul_u64(10).ok_or(DecimalError::Overflow)?;
            }
        } else if shift < 0 {
            for _ in 0..(-shift) {
                den = den.checked_mul_u64(10).ok_or(DecimalError::Overflow)?;
            }
        }

        let (mut q, rem) = num.div_rem(&den);
        if should_round_up(&q, &rem, &den, neg, mode) {
            q = q.checked_add_u64(1).ok_or(DecimalError::Overflow)?;
        }

        let m_u128 = q.to_u128().ok_or(DecimalError::Overflow)?;
        if m_u128 > MAX_MANTISSA_U128 {
            return Err(DecimalError::Overflow);
        }
        let mantissa = if m_u128 == 0 {
            0
        } else if neg {
            -(m_u128 as i128)
        } else {
            m_u128 as i128
        };
        Ok(Self {
            mantissa,
            scale: target_scale,
        })
    }

    /// Rescales `self` to `target_scale` using explicit `RoundingMode`.
    pub fn round(self, target_scale: u8, mode: RoundingMode) -> Result<Self, DecimalError> {
        if target_scale > MAX_PRECISION {
            return Err(DecimalError::InvalidScale);
        }
        if self.scale == target_scale {
            return Ok(self);
        }
        if self.mantissa == 0 {
            return Ok(Self {
                mantissa: 0,
                scale: target_scale,
            });
        }
        let neg = self.mantissa < 0;
        let mag = self.mantissa.unsigned_abs();
        if target_scale > self.scale {
            let diff = (target_scale - self.scale) as usize;
            let scaled = mag
                .checked_mul(POW10_U128[diff])
                .ok_or(DecimalError::Overflow)?;
            if scaled > MAX_MANTISSA_U128 {
                return Err(DecimalError::Overflow);
            }
            let mantissa = if neg {
                -(scaled as i128)
            } else {
                scaled as i128
            };
            Ok(Self {
                mantissa,
                scale: target_scale,
            })
        } else {
            let diff = (self.scale - target_scale) as usize;
            let factor = POW10_U128[diff];
            let q = BigU512::from_u128(mag / factor);
            let rem = BigU512::from_u128(mag % factor);
            let den = BigU512::from_u128(factor);
            let final_q = if should_round_up(&q, &rem, &den, neg, mode) {
                q.checked_add_u64(1).ok_or(DecimalError::Overflow)?
            } else {
                q
            };
            let m_u128 = final_q.to_u128().ok_or(DecimalError::Overflow)?;
            if m_u128 > MAX_MANTISSA_U128 {
                return Err(DecimalError::Overflow);
            }
            let mantissa = if m_u128 == 0 {
                0
            } else if neg {
                -(m_u128 as i128)
            } else {
                m_u128 as i128
            };
            Ok(Self {
                mantissa,
                scale: target_scale,
            })
        }
    }

    /// Validates that `self` fits within a fixed `Decimal<P, S>` contract (SQL DECIMAL / COBOL COMP-3).
    pub fn validate_fixed(self, precision: u8, scale: u8) -> Result<Self, DecimalError> {
        if precision == 0 || precision > MAX_PRECISION || scale > precision {
            return Err(DecimalError::InvalidScale);
        }
        let rescaled = if self.scale <= scale {
            self.round(scale, RoundingMode::Down)?
        } else {
            // Only lossless conversion permitted without explicit rounding
            let diff = (self.scale - scale) as usize;
            let factor = POW10_U128[diff];
            if !self.mantissa.unsigned_abs().is_multiple_of(factor) {
                return Err(DecimalError::PrecisionExceeded);
            }
            Self {
                mantissa: self.mantissa / (factor as i128),
                scale,
            }
        };
        let max_for_p = POW10_U128[precision as usize] - 1;
        if rescaled.mantissa.unsigned_abs() > max_for_p {
            return Err(DecimalError::PrecisionExceeded);
        }
        Ok(rescaled)
    }

    /// Exact mathematical comparison across arbitrary scales (`0.3 == 0.30`).
    pub fn cmp_exact(self, rhs: Self) -> Ordering {
        if self.mantissa == 0 && rhs.mantissa == 0 {
            return Ordering::Equal;
        }
        match (self.mantissa < 0, rhs.mantissa < 0) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            _ => {}
        }

        let neg = self.mantissa < 0;
        let mut a = BigU512::from_u128(self.mantissa.unsigned_abs());
        let mut b = BigU512::from_u128(rhs.mantissa.unsigned_abs());

        if self.scale < rhs.scale {
            // Valid scales are 0..=38; the clamp lets the bounds check fold away (panic-free
            // runtime, VELO-SPEC-039 §2.4) without changing results for any valid `Decimal`.
            let diff = ((rhs.scale - self.scale) as usize).min(MAX_PRECISION as usize);
            a = a.mul_u128_wide(POW10_U128[diff]);
        } else if rhs.scale < self.scale {
            let diff = ((self.scale - rhs.scale) as usize).min(MAX_PRECISION as usize);
            b = b.mul_u128_wide(POW10_U128[diff]);
        }

        let mag_ord = a.cmp(&b);
        if neg { mag_ord.reverse() } else { mag_ord }
    }
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Self) -> bool {
        self.cmp_exact(*other) == Ordering::Equal
    }
}

impl Eq for Decimal {}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cmp_exact(*other)
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.mantissa < 0 {
            f.write_str("-")?;
        }
        let mut mag = self.mantissa.unsigned_abs();
        let mut digits = [b'0'; 40];
        let mut len = 0usize;
        if mag == 0 {
            digits[0] = b'0';
            len = 1;
        } else {
            while mag > 0 {
                digits[len] = b'0' + (mag % 10) as u8;
                mag /= 10;
                len += 1;
            }
            digits[..len].reverse();
        }

        let scale = self.scale as usize;
        if scale == 0 {
            for &d in &digits[..len] {
                f.write_fmt(format_args!("{}", d as char))?;
            }
        } else if len <= scale {
            f.write_str("0.")?;
            for _ in 0..(scale - len) {
                f.write_str("0")?;
            }
            for &d in &digits[..len] {
                f.write_fmt(format_args!("{}", d as char))?;
            }
        } else {
            let split = len - scale;
            for &d in &digits[..split] {
                f.write_fmt(format_args!("{}", d as char))?;
            }
            f.write_str(".")?;
            for &d in &digits[split..len] {
                f.write_fmt(format_args!("{}", d as char))?;
            }
        }
        Ok(())
    }
}

/// ISO-4217 3-byte ASCII currency identifier for runtime `DynamicMoney`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CurrencyCode(pub [u8; 3]);

impl CurrencyCode {
    pub const USD: Self = Self(*b"USD");
    pub const EUR: Self = Self(*b"EUR");
    pub const PEN: Self = Self(*b"PEN");
    pub const GBP: Self = Self(*b"GBP");
    pub const JPY: Self = Self(*b"JPY");

    pub const fn from_bytes(code: [u8; 3]) -> Result<Self, DecimalError> {
        if code[0].is_ascii_uppercase()
            && code[1].is_ascii_uppercase()
            && code[2].is_ascii_uppercase()
        {
            Ok(Self(code))
        } else {
            Err(DecimalError::InvalidFormat)
        }
    }
}

/// Runtime-tagged monetary amount (`DynamicMoney`, VELO-SPEC-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DynamicMoney {
    pub amount: Decimal,
    pub currency: CurrencyCode,
}

impl DynamicMoney {
    pub const fn new(amount: Decimal, currency: CurrencyCode) -> Self {
        Self { amount, currency }
    }

    pub fn checked_add(self, rhs: Self) -> Result<Self, DecimalError> {
        if self.currency != rhs.currency {
            return Err(DecimalError::CurrencyMismatch);
        }
        Ok(Self {
            amount: self.amount.checked_add(rhs.amount)?,
            currency: self.currency,
        })
    }

    pub fn checked_sub(self, rhs: Self) -> Result<Self, DecimalError> {
        if self.currency != rhs.currency {
            return Err(DecimalError::CurrencyMismatch);
        }
        Ok(Self {
            amount: self.amount.checked_sub(rhs.amount)?,
            currency: self.currency,
        })
    }

    pub fn convert(
        self,
        target_currency: CurrencyCode,
        rate: Decimal,
        target_scale: u8,
        mode: RoundingMode,
    ) -> Result<Self, DecimalError> {
        if rate.mantissa <= 0 {
            return Err(DecimalError::InvalidFormat);
        }
        let raw = self.amount.checked_mul(rate)?;
        let rounded = raw.round(target_scale, mode)?;
        Ok(Self {
            amount: rounded,
            currency: target_currency,
        })
    }
}

/// Exact `u128` rounding predicate (requires `den <= u128::MAX / 2`).
fn should_round_up_u128(q: u128, rem: u128, den: u128, neg: bool, mode: RoundingMode) -> bool {
    match mode {
        RoundingMode::Down => false,
        RoundingMode::Up => true,
        RoundingMode::Floor => neg,
        RoundingMode::Ceiling => !neg,
        RoundingMode::HalfUp => (rem << 1) >= den,
        RoundingMode::HalfEven => match (rem << 1).cmp(&den) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => (q & 1) == 1,
        },
    }
}

/// Exact rounding predicate over quotient `q`, remainder `rem` (`0 <= rem < den`),
/// divisor `den` (`den > 0`), and sign `neg`.
fn should_round_up(
    q: &BigU512,
    rem: &BigU512,
    den: &BigU512,
    neg: bool,
    mode: RoundingMode,
) -> bool {
    if rem.is_zero() {
        return false;
    }
    match mode {
        RoundingMode::Down => false,
        RoundingMode::Up => true,
        RoundingMode::Floor => neg,
        RoundingMode::Ceiling => !neg,
        RoundingMode::HalfUp => {
            let twice_rem = rem.shl1();
            twice_rem >= *den
        }
        RoundingMode::HalfEven => {
            let twice_rem = rem.shl1();
            match twice_rem.cmp(den) {
                Ordering::Greater => true,
                Ordering::Less => false,
                Ordering::Equal => q.is_odd(),
            }
        }
    }
}

/// `10^n` without a bounds-check panic (VELO-SPEC-039 §2.4): valid scales are `0..=38`, so the
/// `Err` is unreachable for validated `Decimal`s but keeps the native runtime panic-free.
#[inline]
fn pow10(n: usize) -> Result<u128, DecimalError> {
    POW10_U128.get(n).copied().ok_or(DecimalError::InvalidScale)
}

/// `i128` alignment at the larger scale, or `None` when an aligned mantissa would exceed
/// 38 digits (the caller then takes the exact BigU512 path).
fn align_fast(a: Decimal, b: Decimal) -> Option<(i128, i128, u8)> {
    if a.scale == b.scale {
        return Some((a.mantissa, b.mantissa, a.scale));
    }
    if a.scale < b.scale {
        let diff = (b.scale - a.scale) as usize;
        let scaled = a.mantissa.checked_mul(pow10(diff).ok()? as i128)?;
        (scaled.unsigned_abs() <= MAX_MANTISSA_U128).then_some((scaled, b.mantissa, b.scale))
    } else {
        let (sb, sa, s) = align_fast(b, a)?;
        Some((sa, sb, s))
    }
}

fn signed_add_big(a: Decimal, b: Decimal, _sub: bool) -> Result<Decimal, DecimalError> {
    let mut scale = a.scale.max(b.scale);
    let mut am = BigU512::from_u128(a.mantissa.unsigned_abs());
    let mut bm = BigU512::from_u128(b.mantissa.unsigned_abs());

    if a.scale < scale {
        am = am.mul_u128_wide(pow10((scale - a.scale) as usize)?);
    }
    if b.scale < scale {
        bm = bm.mul_u128_wide(pow10((scale - b.scale) as usize)?);
    }

    let a_neg = a.mantissa < 0;
    let b_neg = b.mantissa < 0;

    let (res_neg, mut res_mag) = if a_neg == b_neg {
        (a_neg, am.checked_add(&bm).ok_or(DecimalError::Overflow)?)
    } else if am >= bm {
        (a_neg, am.sub(&bm))
    } else {
        (b_neg, bm.sub(&am))
    };

    if res_mag.is_zero() {
        return Ok(Decimal { mantissa: 0, scale });
    }

    while res_mag.to_u128().is_none_or(|v| v > MAX_MANTISSA_U128) {
        if scale > 0 {
            let (q, rem) = res_mag.div_rem_u64(10);
            if rem == 0 {
                res_mag = q;
                scale -= 1;
                continue;
            }
        }
        return Err(DecimalError::Overflow);
    }

    let m = res_mag.to_u128().ok_or(DecimalError::Overflow)?;
    if m > MAX_MANTISSA_U128 {
        return Err(DecimalError::Overflow);
    }
    Ok(Decimal {
        mantissa: if res_neg { -(m as i128) } else { m as i128 },
        scale,
    })
}

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// Fixed-width 512-bit unsigned integer (`[u64; 8]` little-endian limbs) for
/// exact intermediate decimal arithmetic in `#![no_std]` with zero allocations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BigU512 {
    limbs: [u64; 8],
}

impl BigU512 {
    const ZERO: Self = Self { limbs: [0; 8] };

    const fn from_u128(v: u128) -> Self {
        Self {
            limbs: [v as u64, (v >> 64) as u64, 0, 0, 0, 0, 0, 0],
        }
    }

    const fn is_zero(&self) -> bool {
        self.limbs[0] == 0
            && self.limbs[1] == 0
            && self.limbs[2] == 0
            && self.limbs[3] == 0
            && self.limbs[4] == 0
            && self.limbs[5] == 0
            && self.limbs[6] == 0
            && self.limbs[7] == 0
    }

    const fn is_odd(&self) -> bool {
        (self.limbs[0] & 1) == 1
    }

    const fn to_u128(self) -> Option<u128> {
        if self.limbs[2] != 0
            || self.limbs[3] != 0
            || self.limbs[4] != 0
            || self.limbs[5] != 0
            || self.limbs[6] != 0
            || self.limbs[7] != 0
        {
            return None;
        }
        Some((self.limbs[0] as u128) | ((self.limbs[1] as u128) << 64))
    }

    fn checked_add_u64(mut self, rhs: u64) -> Option<Self> {
        let mut carry = rhs as u128;
        for limb in &mut self.limbs {
            let sum = (*limb as u128) + carry;
            *limb = sum as u64;
            carry = sum >> 64;
            if carry == 0 {
                return Some(self);
            }
        }
        None
    }

    fn checked_add(&self, rhs: &Self) -> Option<Self> {
        let mut out = [0u64; 8];
        let mut carry: u128 = 0;
        for i in 0..8 {
            let sum = (self.limbs[i] as u128) + (rhs.limbs[i] as u128) + carry;
            out[i] = sum as u64;
            carry = sum >> 64;
        }
        if carry != 0 {
            None
        } else {
            Some(Self { limbs: out })
        }
    }

    /// Assumes `*self >= *rhs`.
    fn sub(&self, rhs: &Self) -> Self {
        let mut out = [0u64; 8];
        let mut borrow: u128 = 0;
        for i in 0..8 {
            let a = self.limbs[i] as u128;
            let b = (rhs.limbs[i] as u128) + borrow;
            if a >= b {
                out[i] = (a - b) as u64;
                borrow = 0;
            } else {
                out[i] = ((1u128 << 64) + a - b) as u64;
                borrow = 1;
            }
        }
        Self { limbs: out }
    }

    fn checked_mul_u64(mut self, rhs: u64) -> Option<Self> {
        let mut carry: u128 = 0;
        let factor = rhs as u128;
        for limb in &mut self.limbs {
            let prod = (*limb as u128) * factor + carry;
            *limb = prod as u64;
            carry = prod >> 64;
        }
        if carry != 0 {
            None
        } else {
            Some(self)
        }
    }

    fn mul_u128(a: u128, b: u128) -> Self {
        let a0 = a as u64 as u128;
        let a1 = (a >> 64) as u64 as u128;
        let b0 = b as u64 as u128;
        let b1 = (b >> 64) as u64 as u128;

        let p00 = a0 * b0;
        let p01 = a0 * b1;
        let p10 = a1 * b0;
        let p11 = a1 * b1;

        let l0 = p00 as u64;
        let mid1 = (p00 >> 64) + (p01 as u64 as u128) + (p10 as u64 as u128);
        let l1 = mid1 as u64;
        let mid2 = (mid1 >> 64) + (p01 >> 64) + (p10 >> 64) + (p11 as u64 as u128);
        let l2 = mid2 as u64;
        let l3 = ((mid2 >> 64) + (p11 >> 64)) as u64;

        Self {
            limbs: [l0, l1, l2, l3, 0, 0, 0, 0],
        }
    }

    fn mul_u128_wide(&self, rhs: u128) -> Self {
        let b = [rhs as u64, (rhs >> 64) as u64];
        let mut out = [0u64; 8];
        for (i, &limb_a) in self.limbs.iter().enumerate().take(6) {
            let ai = limb_a as u128;
            if ai == 0 {
                continue;
            }
            let mut carry: u128 = 0;
            for (j, &limb_b) in b.iter().enumerate() {
                let idx = i + j;
                let prod = ai * (limb_b as u128) + (out[idx] as u128) + carry;
                out[idx] = prod as u64;
                carry = prod >> 64;
            }
            let mut k = i + 2;
            while carry > 0 && k < 8 {
                let sum = (out[k] as u128) + carry;
                out[k] = sum as u64;
                carry = sum >> 64;
                k += 1;
            }
        }
        Self { limbs: out }
    }

    fn div_rem_u64(&self, divisor: u64) -> (Self, u64) {
        let mut q = [0u64; 8];
        let mut rem: u128 = 0;
        let d = divisor as u128;
        for i in (0..8).rev() {
            let cur = (rem << 64) | (self.limbs[i] as u128);
            q[i] = (cur / d) as u64;
            rem = cur % d;
        }
        (Self { limbs: q }, rem as u64)
    }

    fn shl1(&self) -> Self {
        let mut out = [0u64; 8];
        let mut carry = 0u64;
        for i in 0..8 {
            out[i] = (self.limbs[i] << 1) | carry;
            carry = self.limbs[i] >> 63;
        }
        Self { limbs: out }
    }

    fn bit(&self, idx: usize) -> bool {
        ((self.limbs[idx / 64] >> (idx % 64)) & 1) == 1
    }

    fn set_bit(&mut self, idx: usize) {
        self.limbs[idx / 64] |= 1u64 << (idx % 64);
    }

    fn highest_bit(&self) -> Option<usize> {
        for i in (0..8).rev() {
            if self.limbs[i] != 0 {
                return Some(i * 64 + (63 - self.limbs[i].leading_zeros() as usize));
            }
        }
        None
    }

    fn div_rem(&self, divisor: &Self) -> (Self, Self) {
        debug_assert!(!divisor.is_zero());
        if self < divisor {
            return (Self::ZERO, *self);
        }
        let mut q = Self::ZERO;
        let mut r = Self::ZERO;
        let top = self.highest_bit().unwrap_or(0);
        for bit_idx in (0..=top).rev() {
            r = r.shl1();
            if self.bit(bit_idx) {
                r.limbs[0] |= 1;
            }
            if r >= *divisor {
                r = r.sub(divisor);
                q.set_bit(bit_idx);
            }
        }
        (q, r)
    }
}

impl PartialOrd for BigU512 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for BigU512 {
    fn cmp(&self, other: &Self) -> Ordering {
        for i in (0..8).rev() {
            match self.limbs[i].cmp(&other.limbs[i]) {
                Ordering::Equal => continue,
                ord => return ord,
            }
        }
        Ordering::Equal
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::string::ToString;

    #[test]
    fn exact_point_one_plus_point_two_equals_point_three() {
        let a = Decimal::parse_str("0.1").unwrap();
        let b = Decimal::parse_str("0.2").unwrap();
        let c = a.checked_add(b).unwrap();
        let expected = Decimal::parse_str("0.3").unwrap();
        assert_eq!(c, expected);
        assert_eq!(c.to_string(), "0.3");
    }

    #[test]
    fn add_alignment_overflow_keeps_larger_scale_like_wasm() {
        // Aligning `10^35 (scale 2)` to scale 3 exceeds 38 digits; the exact path must trim
        // trailing zeros of the result only, keeping scale 2 (WASM `dec_add_sub` parity).
        let a = Decimal::parse_str("100000000000000000000000000000000000.00").unwrap();
        let b = Decimal::parse_str("1.000").unwrap();
        let c = a.checked_add(b).unwrap();
        assert_eq!(c.to_string(), "100000000000000000000000000000000001.00");
        let d = a.checked_sub(b).unwrap();
        assert_eq!(d.to_string(), "99999999999999999999999999999999999.000");
    }

    #[test]
    fn equality_across_scales_and_preserves_display_scale() {
        let a = Decimal::parse_str("0.3").unwrap();
        let b = Decimal::parse_str("0.300").unwrap();
        assert_eq!(a, b);
        assert_eq!(b.to_string(), "0.300");
        assert_eq!(
            Decimal::parse_str("-0.00").unwrap(),
            Decimal::parse_str("0").unwrap()
        );
    }

    #[test]
    fn non_terminating_division_is_rejected() {
        let one = Decimal::parse_str("1").unwrap();
        let three = Decimal::parse_str("3").unwrap();
        assert_eq!(
            one.checked_div_exact(three),
            Err(DecimalError::NonTerminatingDivision)
        );

        let eight = Decimal::parse_str("8").unwrap();
        assert_eq!(
            one.checked_div_exact(eight).unwrap(),
            Decimal::parse_str("0.125").unwrap()
        );
    }

    #[test]
    fn all_six_rounding_modes_match_financial_reference_table() {
        let cases: &[(&str, RoundingMode, &str)] = &[
            // HALF_UP
            ("2.5", RoundingMode::HalfUp, "3"),
            ("3.5", RoundingMode::HalfUp, "4"),
            ("-2.5", RoundingMode::HalfUp, "-3"),
            ("-3.5", RoundingMode::HalfUp, "-4"),
            // HALF_EVEN (banker's rounding)
            ("2.5", RoundingMode::HalfEven, "2"),
            ("3.5", RoundingMode::HalfEven, "4"),
            ("-2.5", RoundingMode::HalfEven, "-2"),
            ("-3.5", RoundingMode::HalfEven, "-4"),
            // DOWN
            ("2.9", RoundingMode::Down, "2"),
            ("-2.9", RoundingMode::Down, "-2"),
            // UP
            ("2.1", RoundingMode::Up, "3"),
            ("-2.1", RoundingMode::Up, "-3"),
            // FLOOR
            ("2.9", RoundingMode::Floor, "2"),
            ("-2.1", RoundingMode::Floor, "-3"),
            // CEILING
            ("2.1", RoundingMode::Ceiling, "3"),
            ("-2.9", RoundingMode::Ceiling, "-2"),
        ];

        for &(src, mode, expected) in cases {
            let d = Decimal::parse_str(src).unwrap();
            let rounded = d.round(0, mode).unwrap();
            assert_eq!(
                rounded.to_string(),
                expected,
                "round({src}, 0, {mode:?}) expected {expected}"
            );
        }
    }

    #[test]
    fn div_round_handles_one_third_with_all_modes() {
        let one = Decimal::parse_str("1").unwrap();
        let three = Decimal::parse_str("3").unwrap();
        let neg_one = Decimal::parse_str("-1").unwrap();

        assert_eq!(
            one.checked_div_round(three, 2, RoundingMode::Down)
                .unwrap()
                .to_string(),
            "0.33"
        );
        assert_eq!(
            one.checked_div_round(three, 2, RoundingMode::Up)
                .unwrap()
                .to_string(),
            "0.34"
        );
        assert_eq!(
            neg_one
                .checked_div_round(three, 2, RoundingMode::Floor)
                .unwrap()
                .to_string(),
            "-0.34"
        );
        assert_eq!(
            neg_one
                .checked_div_round(three, 2, RoundingMode::Ceiling)
                .unwrap()
                .to_string(),
            "-0.33"
        );
    }

    #[test]
    fn overflow_never_wraps_or_truncates_silently() {
        let max = Decimal::from_parts(MAX_MANTISSA, 0).unwrap();
        let one = Decimal::ONE;
        assert_eq!(max.checked_add(one), Err(DecimalError::Overflow));
        assert_eq!(
            max.checked_mul(Decimal::from_i64(2)),
            Err(DecimalError::Overflow)
        );
    }

    #[test]
    fn fixed_decimal_contract_enforces_precision_and_scale() {
        let v = Decimal::parse_str("123.45").unwrap();
        assert!(v.validate_fixed(5, 2).is_ok());
        assert_eq!(v.validate_fixed(4, 2), Err(DecimalError::PrecisionExceeded));
        assert_eq!(v.validate_fixed(5, 1), Err(DecimalError::PrecisionExceeded));
    }

    #[test]
    fn dynamic_money_rejects_currency_mismatch() {
        let usd = DynamicMoney::new(Decimal::parse_str("10.00").unwrap(), CurrencyCode::USD);
        let eur = DynamicMoney::new(Decimal::parse_str("5.00").unwrap(), CurrencyCode::EUR);
        assert_eq!(usd.checked_add(eur), Err(DecimalError::CurrencyMismatch));

        let usd2 = DynamicMoney::new(Decimal::parse_str("2.50").unwrap(), CurrencyCode::USD);
        assert_eq!(
            usd.checked_add(usd2).unwrap().amount.to_string(),
            "12.50"
        );
    }
}
