//! The vertex filters, applied to decoded elements in place. The maths
//! follows the reference decoder in double precision, including the way
//! JavaScript rounds and stores numbers: half rounds up toward positive
//! infinity, a value that is not finite stores as zero and anything else
//! wraps to the width of the component.

use super::{DecodeError, Filter};

/// Applies `filter` to `data`, elements of `stride` bytes.
pub(super) fn apply(data: &mut [u8], stride: usize, filter: Filter) -> Result<(), DecodeError> {
    match (filter, stride) {
        (Filter::None, _) => {}
        (Filter::Octahedral | Filter::Color, s) if s != 4 && s != 8 => {
            return Err(DecodeError::BadStride(s));
        }
        (Filter::Quaternion, s) if s != 8 => return Err(DecodeError::BadStride(s)),
        (Filter::Exponential, s) if s % 4 != 0 => return Err(DecodeError::BadStride(s)),
        (Filter::Octahedral, _) => octahedral(data, stride),
        (Filter::Quaternion, _) => quaternion(data),
        (Filter::Exponential, _) => exponential(data),
        (Filter::Color, _) => color(data, stride),
    }
    Ok(())
}

/// JavaScript's `Math.round` followed by a store into an integer typed
/// array of `bits` bits: the low bits of the rounded value, zero when the
/// value is not finite.
pub(super) fn store(x: f64) -> i64 {
    if !x.is_finite() {
        return 0;
    }
    let rounded = (x + 0.5).floor();
    // An exact integer, so the remainder is exact too.
    (rounded % 4_294_967_296.0) as i64
}

/// The components of one element as signed integers (8 or 16 bit).
fn read(row: &[u8], wide: bool) -> [i32; 4] {
    let mut out = [0i32; 4];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = if wide {
            i32::from(i16::from_le_bytes([row[i * 2], row[i * 2 + 1]]))
        } else {
            i32::from(row[i] as i8)
        };
    }
    out
}

/// Writes components back, keeping the low 8 or 16 bits of each.
fn write(row: &mut [u8], wide: bool, values: [i64; 4]) {
    for (i, v) in values.into_iter().enumerate() {
        if wide {
            row[i * 2..i * 2 + 2].copy_from_slice(&(v as u16).to_le_bytes());
        } else {
            row[i] = v as u8;
        }
    }
}

/// Unit vectors stored as octahedral x, y and a shared scale, then a free
/// fourth component that stays as it is.
fn octahedral(data: &mut [u8], stride: usize) {
    let wide = stride == 8;
    let max = if wide { 32767.0 } else { 127.0 };
    for row in data.chunks_exact_mut(stride) {
        let [x, y, one, w] = read(row, wide);
        let mut x = f64::from(x) / f64::from(one);
        let mut y = f64::from(y) / f64::from(one);
        let z = 1.0 - x.abs() - y.abs();
        let t = (-z).max(0.0);
        x -= if x >= 0.0 { t } else { -t };
        y -= if y >= 0.0 { t } else { -t };
        let h = max / (x * x + y * y + z * z).sqrt();
        write(
            row,
            wide,
            [store(x * h), store(y * h), store(z * h), i64::from(w)],
        );
    }
}

/// Rotations stored as three 15 bit components and the index of the
/// largest one in the low bits of the fourth.
fn quaternion(data: &mut [u8]) {
    for row in data.chunks_exact_mut(8) {
        let [a, b, c, input_w] = read(row, true);
        let largest = (input_w & 0x03) as usize;
        let s = std::f64::consts::FRAC_1_SQRT_2 / f64::from(input_w | 0x03);
        let (x, y, z) = (f64::from(a) * s, f64::from(b) * s, f64::from(c) * s);
        let w = (1.0 - x * x - y * y - z * z).max(0.0).sqrt();
        let mut out = [0i64; 4];
        out[(largest + 1) % 4] = store(x * 32767.0);
        out[(largest + 2) % 4] = store(y * 32767.0);
        out[(largest + 3) % 4] = store(z * 32767.0);
        out[largest] = store(w * 32767.0);
        write(row, true, out);
    }
}

/// Floats stored as an 8 bit exponent and a 24 bit signed mantissa.
fn exponential(data: &mut [u8]) {
    for word in data.chunks_exact_mut(4) {
        let v = i32::from_le_bytes([word[0], word[1], word[2], word[3]]);
        let exp = v >> 24;
        let mantissa = (v << 8) >> 8;
        // 2 to the exp, built exactly: the exponent is -128 to 127.
        let scale = f64::from_bits(((exp + 1023) as u64) << 52);
        word.copy_from_slice(&((scale * f64::from(mantissa)) as f32).to_le_bytes());
    }
}

/// Colours stored as YCoCg with a one bit shorter alpha whose top set bit
/// tells the scale.
fn color(data: &mut [u8], stride: usize) {
    let wide = stride == 8;
    let max_int = if wide { 65535.0 } else { 255.0 };
    for row in data.chunks_exact_mut(stride) {
        let [_, co, cg, _] = read(row, wide);
        // The luma and the alpha are unsigned.
        let unsigned = |i: usize| {
            if wide {
                i32::from(u16::from_le_bytes([row[i * 2], row[i * 2 + 1]]))
            } else {
                i32::from(row[i])
            }
        };
        let (y, alpha_input) = (unsigned(0), unsigned(3));
        // Recover the scale from the highest set bit of the alpha.
        let alpha_bit = 31 - alpha_input.leading_zeros() as i32;
        let scale = (1i32 << (alpha_bit + 1)) - 1;
        let r = y + co - cg;
        let g = y + cg;
        let b = y - co - cg;
        // Expand the alpha by one bit, replicating the last bit.
        let mut a = alpha_input & (scale >> 1);
        a = (a << 1) | (a & 1);
        let ss = max_int / f64::from(scale);
        write(
            row,
            wide,
            [
                store(f64::from(r) * ss),
                store(f64::from(g) * ss),
                store(f64::from(b) * ss),
                store(f64::from(a) * ss),
            ],
        );
    }
}
