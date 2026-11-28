//! The vertex codec: attribute bytes in blocks of up to 256 elements, each
//! byte column stored as zigzag deltas in groups of 16, with per column
//! control modes (version 1) and per four byte channel modes.

use super::{DecodeError, Reader, dezig, output_size};

/// Bits per delta for the two bit group mode, per format: version 0, then
/// version 1 with control mode 0 and with control mode 1.
const HEADER_MODES: [[usize; 4]; 3] = [[0, 2, 4, 8], [0, 1, 2, 4], [1, 2, 4, 8]];

/// Decodes the stream into `count * stride` bytes, before any filter.
pub(super) fn decode(source: &[u8], count: usize, stride: usize) -> Result<Vec<u8>, DecodeError> {
    if stride == 0 || !stride.is_multiple_of(4) || stride > 256 {
        return Err(DecodeError::BadStride(stride));
    }
    let version = match source.first() {
        Some(0xa0) => 0,
        Some(0xa1) => 1,
        Some(b) => return Err(DecodeError::BadHeader(*b)),
        None => return Err(DecodeError::Truncated),
    };
    let total = output_size(count, stride)?;
    let tail_size = if version == 0 {
        stride
    } else {
        stride + stride / 4
    };
    let tail_padded = tail_size.max(if version == 0 { 32 } else { 24 });
    let body_end = source
        .len()
        .checked_sub(tail_padded)
        .filter(|end| *end >= 1)
        .ok_or(DecodeError::Truncated)?;
    let tail = &source[source.len() - tail_size..];
    let mut previous = tail[..stride].to_vec();
    let channels = &tail[stride..];
    if count > 0 && channels.iter().any(|c| c & 0x03 == 0x03) {
        return Err(DecodeError::BadChannel);
    }

    let max_block = ((0x2000 / stride) & !0x0f).min(0x100);
    // Every block needs at least its control bytes (version 1) or one
    // header byte per column (version 0): refuse before allocating.
    let min_block = if version == 0 { stride } else { stride / 4 };
    if (body_end - 1) / min_block < count.div_ceil(max_block) {
        return Err(DecodeError::Truncated);
    }

    let mut out = vec![0u8; total];
    let mut deltas = vec![0u8; max_block * stride];
    let mut reader = Reader::new(&source[..body_end], 1);
    for base in (0..count).step_by(max_block) {
        let n = (count - base).min(max_block);
        let groups = n.div_ceil(16);
        // Columns are padded to whole groups, so a short last group cannot
        // spill into the next column.
        let column = groups * 16;
        let controls = if version == 0 {
            &[][..]
        } else {
            reader.take(stride / 4)?
        };
        deltas[..column * stride].fill(0);
        for byte in 0..stride {
            let control = controls
                .get(byte >> 2)
                .map_or(0, |c| usize::from((c >> ((byte & 3) << 1)) & 3));
            let target = &mut deltas[byte * column..(byte + 1) * column];
            match control {
                2 => continue,
                3 => {
                    target[..n].copy_from_slice(reader.take(n)?);
                    continue;
                }
                _ => {}
            }
            let header = reader.take(groups.div_ceil(4))?;
            let table = &HEADER_MODES[if version == 0 { 0 } else { control + 1 }];
            for group in 0..groups {
                let mode = (header[group >> 2] >> ((group & 3) << 1)) & 3;
                let group_deltas = &mut target[group * 16..group * 16 + 16];
                read_group(&mut reader, table[usize::from(mode)], group_deltas)?;
            }
        }
        let block = &mut out[base * stride..(base + n) * stride];
        apply_deltas(block, &deltas, (n, column), &mut previous, channels);
    }
    reader.finish()?;
    Ok(out)
}

/// Reads one group of 16 byte deltas coded with `bits` per delta: 0 (all
/// zero), 1, 2 or 4 (sentinel coding) or 8 (verbatim).
fn read_group(reader: &mut Reader<'_>, bits: usize, out: &mut [u8]) -> Result<(), DecodeError> {
    match bits {
        0 => {}
        1 | 2 | 4 => {
            let flags = reader.take(bits * 2)?;
            let sentinel = (1u8 << bits) - 1;
            for (m, slot) in out.iter_mut().enumerate() {
                let shift = if bits == 1 {
                    m & 7
                } else {
                    8 - bits - (m % (8 / bits)) * bits
                };
                let delta = (flags[m * bits / 8] >> shift) & sentinel;
                *slot = if delta == sentinel {
                    reader.byte()?
                } else {
                    delta
                };
            }
        }
        _ => out.copy_from_slice(reader.take(16)?),
    }
    Ok(())
}

/// Turns one block of transposed deltas back into elements: per four byte
/// channel, byte deltas, 16 bit deltas or rotated 32 bit XOR deltas against
/// the previous element.
fn apply_deltas(
    block: &mut [u8],
    deltas: &[u8],
    (n, column): (usize, usize),
    previous: &mut [u8],
    channels: &[u8],
) {
    let stride = previous.len();
    let at = |byte: usize, elem: usize| u32::from(deltas[byte * column + elem]);
    for (elem, row) in block.chunks_exact_mut(stride).enumerate().take(n) {
        for group in (0..stride).step_by(4) {
            let mode = channels.get(group >> 2).copied().unwrap_or(0);
            match mode & 0x03 {
                0 => {
                    for byte in group..group + 4 {
                        let delta = dezig(at(byte, elem));
                        let value = (i32::from(previous[byte]) + delta) & 0xff;
                        previous[byte] = value as u8;
                        row[byte] = value as u8;
                    }
                }
                1 => {
                    for byte in (group..group + 4).step_by(2) {
                        let delta = dezig(at(byte, elem) + (at(byte + 1, elem) << 8));
                        let value = i32::from(previous[byte])
                            + (i32::from(previous[byte + 1]) << 8)
                            + delta;
                        let value = (value & 0xffff) as u16;
                        for (k, b) in value.to_le_bytes().into_iter().enumerate() {
                            previous[byte + k] = b;
                            row[byte + k] = b;
                        }
                    }
                }
                _ => {
                    let delta = at(group, elem)
                        | (at(group + 1, elem) << 8)
                        | (at(group + 2, elem) << 16)
                        | (at(group + 3, elem) << 24);
                    let before = u32::from_le_bytes([
                        previous[group],
                        previous[group + 1],
                        previous[group + 2],
                        previous[group + 3],
                    ]);
                    let value = before ^ delta.rotate_right(u32::from(mode >> 4));
                    for (k, b) in value.to_le_bytes().into_iter().enumerate() {
                        previous[group + k] = b;
                        row[group + k] = b;
                    }
                }
            }
        }
    }
}
