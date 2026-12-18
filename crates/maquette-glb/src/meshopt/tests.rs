//! Tests for the meshopt decoder: streams made by the npm encoder (see
//! `vectors.rs`) decode to the inputs they were made from, the filters
//! match the reference decoder, and nothing malformed panics.

mod encoder_tests;
mod glb_tests;
mod hostile_tests;

use super::vectors::{self as v, hex};
use super::vectors_filters as f;
use super::*;

/// Mirror of the encoder script's `bytesPattern`.
fn bytes_pattern(count: u32, stride: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for vertex in 0..count {
        for k in 0..stride {
            let b = match k {
                3 => 0x40,
                0 => vertex * 3,
                1 => (vertex * vertex) >> 4,
                2 => vertex.wrapping_mul(2_654_435_761) >> 24,
                _ => vertex * (k + 1),
            };
            out.push(b as u8);
        }
    }
    out
}

/// Mirror of `noise`.
fn noise(count: u32, stride: u32) -> Vec<u8> {
    (0..count * stride)
        .map(|i| ((i + 1).wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect()
}

/// Mirror of `floats300`: 300 positions as little endian f32.
fn floats300() -> Vec<u8> {
    let mut out = Vec::new();
    for vertex in 0..300u32 {
        let (x, y, z) = (
            f64::from(vertex) * 0.37,
            f64::from(vertex * vertex % 97) * 0.11,
            f64::from(300 - vertex) * 0.05,
        );
        for c in [x, y, z] {
            out.extend_from_slice(&(c as f32).to_le_bytes());
        }
    }
    out
}

/// Mirror of `grid`: `n` by `n` quads as triangles.
fn grid(n: u32) -> Vec<u32> {
    let w = n + 1;
    let mut out = Vec::new();
    for j in 0..n {
        for i in 0..n {
            let (a, b, c, d) = (
                j * w + i,
                j * w + i + 1,
                (j + 1) * w + i + 1,
                (j + 1) * w + i,
            );
            out.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    out
}

fn random_indices() -> Vec<u32> {
    let mut s = 12345u32;
    (0..600)
        .map(|_| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (s >> 8) % 5000
        })
        .collect()
}

fn sequence() -> Vec<u32> {
    (0..100).map(|i| (i * 37) % 200 + i / 7).collect()
}

fn words(bytes: &[u8], stride: usize) -> Vec<u32> {
    bytes
        .chunks(stride)
        .map(|c| {
            let mut w = [0u8; 4];
            w[..stride].copy_from_slice(c);
            u32::from_le_bytes(w)
        })
        .collect()
}

/// A triangle list with every triangle rotated to start at its smallest
/// index: the encoder may rotate a triangle, never flip it.
fn canonical(indices: &[u32]) -> Vec<[u32; 3]> {
    indices
        .chunks(3)
        .map(|t| {
            (0..3)
                .map(|r| [t[r], t[(r + 1) % 3], t[(r + 2) % 3]])
                .min()
                .unwrap_or([0; 3])
        })
        .collect()
}

fn vertices(stream: &str, count: usize, stride: usize) -> Vec<u8> {
    decode_vertex_buffer(&hex(stream), count, stride, Filter::None).expect("decodes")
}

#[test]
fn a_version_0_vertex_stream_decodes_to_the_bytes_it_was_made_from() {
    let out = vertices(v::VERTEX_V0, 300, 12);
    assert_eq!(out, bytes_pattern(300, 12));
}

#[test]
fn a_version_1_vertex_stream_decodes_to_the_bytes_it_was_made_from() {
    for stream in [v::VERTEX_V1, v::VERTEX_V1_LEVEL0] {
        assert_eq!(vertices(stream, 300, 12), bytes_pattern(300, 12));
    }
}

#[test]
fn a_vertex_stream_of_two_byte_channel_floats_decodes_to_the_floats() {
    assert_eq!(vertices(v::VERTEX_V1_FLOATS, 300, 12), floats300());
}

#[test]
fn a_vertex_stream_with_xor_channels_decodes_to_the_floats() {
    let expected = hex(v::VERTEX_V1_XOR_EXPECTED);
    assert_eq!(vertices(v::VERTEX_V1_XOR, 64, 12), expected);
}

#[test]
fn noisy_vertex_streams_decode_in_both_versions() {
    for stream in [v::VERTEX_V0_NOISE, v::VERTEX_V1_NOISE] {
        assert_eq!(vertices(stream, 40, 8), noise(40, 8));
    }
}

#[test]
fn a_triangle_list_decodes_to_the_indices_it_was_made_from() {
    let grid = grid(8);
    let out = decode_index_buffer(&hex(v::TRIANGLES_GRID_U16), grid.len(), 2).expect("decodes");
    assert_eq!(canonical(&words(&out, 2)), canonical(&grid));

    let random = random_indices();
    let out = decode_index_buffer(&hex(v::TRIANGLES_RANDOM_U32), random.len(), 4).expect("decodes");
    assert_eq!(canonical(&words(&out, 4)), canonical(&random));
}

#[test]
fn an_index_sequence_decodes_to_the_indices_it_was_made_from() {
    let expected = sequence();
    for (stream, stride) in [(v::SEQUENCE_U16, 2), (v::SEQUENCE_U32, 4)] {
        let out = decode_index_sequence(&hex(stream), expected.len(), stride).expect("decodes");
        assert_eq!(words(&out, stride), expected);
    }
}

/// A hand made triangle list: one triangle of fresh vertices, then one
/// that continues its first edge with the code `0x0d`.
fn code_13_stream(header: u8) -> Vec<u8> {
    let mut stream = vec![header, 0xf0, 0x0d];
    stream.extend_from_slice(&[0; 16]);
    stream
}

#[test]
fn index_codes_13_and_14_depend_on_the_format_version() {
    // Version 0 reads them from the vertex fifo, which starts out zeroed.
    let v0 = decode_index_buffer(&code_13_stream(0xe0), 6, 4).expect("version 0");
    assert_eq!(words(&v0, 4), [0, 1, 2, 0, 2, 0]);
    // Version 1 means the last free index minus one.
    let v1 = decode_index_buffer(&code_13_stream(0xe1), 6, 4).expect("version 1");
    assert_eq!(words(&v1, 4), [0, 1, 2, 0, 2, u32::MAX]);
}

#[test]
fn the_encoder_writes_version_1_index_streams() {
    // The npm encoder cannot write version 0, so that path is only covered
    // by the hand made stream above.
    assert_eq!(hex(v::TRIANGLES_GRID_U16)[0], 0xe1);
    assert_eq!(hex(v::SEQUENCE_U16)[0], 0xd1);
}

fn filtered(stream: &str, expected: &str, count: usize, stride: usize, filter: Filter) -> Vec<u8> {
    let out = decode_vertex_buffer(&hex(stream), count, stride, filter).expect("decodes");
    assert_eq!(out, hex(expected), "{filter:?} at stride {stride}");
    out
}

#[test]
fn octahedral_vectors_match_the_reference_decoder_and_have_unit_length() {
    let out = filtered(f::OCT4, f::OCT4_EXPECTED, 24, 4, Filter::Octahedral);
    for e in out.chunks(4) {
        let n = e[..3].iter().map(|b| f64::from(*b as i8) / 127.0);
        let len = n.map(|c| c * c).sum::<f64>().sqrt();
        assert!((len - 1.0).abs() < 0.03, "length {len}");
    }
    let out = filtered(f::OCT8, f::OCT8_EXPECTED, 24, 8, Filter::Octahedral);
    for e in out.chunks(8) {
        let n = (0..3).map(|i| f64::from(i16::from_le_bytes([e[i * 2], e[i * 2 + 1]])) / 32767.0);
        let len = n.map(|c| c * c).sum::<f64>().sqrt();
        assert!((len - 1.0).abs() < 0.001, "length {len}");
    }
}

#[test]
fn quaternions_match_the_reference_decoder_and_have_unit_length() {
    let out = filtered(f::QUAT, f::QUAT_EXPECTED, 24, 8, Filter::Quaternion);
    for e in out.chunks(8) {
        let n = (0..4).map(|i| f64::from(i16::from_le_bytes([e[i * 2], e[i * 2 + 1]])) / 32767.0);
        let len = n.map(|c| c * c).sum::<f64>().sqrt();
        assert!((len - 1.0).abs() < 0.002, "length {len}");
    }
}

#[test]
fn exponential_floats_match_the_reference_decoder() {
    let out = filtered(f::EXP, f::EXP_EXPECTED, 24, 12, Filter::Exponential);
    assert!(
        out.chunks(4)
            .all(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]).is_finite())
    );
}

#[test]
fn colours_match_the_reference_decoder() {
    filtered(f::COLOR4, f::COLOR4_EXPECTED, 24, 4, Filter::Color);
    filtered(f::COLOR8, f::COLOR8_EXPECTED, 24, 8, Filter::Color);
}

#[test]
fn rounding_follows_javascript_and_odd_values_store_as_zero() {
    assert_eq!(filters::store(2.5), 3);
    assert_eq!(filters::store(-2.5), -2);
    assert_eq!(filters::store(-0.5), 0);
    assert_eq!(filters::store(f64::NAN), 0);
    assert_eq!(filters::store(f64::INFINITY), 0);
    assert_eq!(filters::store(257.0) as u8, 1);
    assert_eq!(filters::store(-129.0) as i8, 127);
}

#[test]
fn a_filter_that_does_not_fit_the_stride_is_an_error() {
    let stream = hex(f::OCT4);
    assert_eq!(
        decode_vertex_buffer(&stream, 24, 4, Filter::Quaternion),
        Err(DecodeError::BadStride(4))
    );
    let stream = hex(v::VERTEX_V1);
    assert_eq!(
        decode_vertex_buffer(&stream, 300, 12, Filter::Octahedral),
        Err(DecodeError::BadStride(12))
    );
    assert_eq!(
        decode_vertex_buffer(&stream, 300, 12, Filter::Color),
        Err(DecodeError::BadStride(12))
    );
}

#[test]
fn malformed_streams_are_errors() {
    let vertex = hex(v::VERTEX_V1);
    let mut bad_header = vertex.clone();
    bad_header[0] = 0xa2;
    assert_eq!(
        decode_vertex_buffer(&bad_header, 300, 12, Filter::None),
        Err(DecodeError::BadHeader(0xa2))
    );
    assert_eq!(
        decode_vertex_buffer(&[], 300, 12, Filter::None),
        Err(DecodeError::Truncated)
    );
    // Too many elements for the data, too few, and a bad element size.
    assert!(decode_vertex_buffer(&vertex, 4000, 12, Filter::None).is_err());
    assert!(decode_vertex_buffer(&vertex, 100, 12, Filter::None).is_err());
    assert_eq!(
        decode_vertex_buffer(&vertex, 300, 6, Filter::None),
        Err(DecodeError::BadStride(6))
    );
    // A channel mode that does not exist.
    let mut channel = vertex.clone();
    let last = channel.len() - 1;
    channel[last] = 0x03;
    assert_eq!(
        decode_vertex_buffer(&channel, 300, 12, Filter::None),
        Err(DecodeError::BadChannel)
    );

    let triangles = hex(v::TRIANGLES_GRID_U16);
    assert_eq!(
        decode_index_buffer(&triangles, 385, 2),
        Err(DecodeError::BadCount(385))
    );
    assert_eq!(
        decode_index_buffer(&triangles, 384, 3),
        Err(DecodeError::BadStride(3))
    );
    assert_eq!(
        decode_index_buffer(&hex(v::SEQUENCE_U16), 384, 2),
        Err(DecodeError::BadHeader(0xd1))
    );
    assert!(decode_index_buffer(&triangles, 600, 2).is_err());
    assert_eq!(
        decode_index_sequence(&hex(v::SEQUENCE_U16), 200, 2),
        Err(DecodeError::Truncated)
    );
    // A number that never ends.
    let mut endless = vec![0xd1];
    endless.extend_from_slice(&[0xff; 8]);
    assert_eq!(
        decode_index_sequence(&endless, 1, 2),
        Err(DecodeError::BadNumber)
    );
}

#[test]
fn absurd_counts_are_refused_without_allocating() {
    let vertex = hex(v::VERTEX_V1);
    for count in [usize::MAX, usize::MAX / 12, 1 << 40] {
        assert!(decode_vertex_buffer(&vertex, count, 12, Filter::None).is_err());
    }
    assert!(decode_index_sequence(&hex(v::SEQUENCE_U16), usize::MAX, 2).is_err());
    assert!(decode_index_buffer(&hex(v::TRIANGLES_GRID_U16), usize::MAX - 2, 4).is_err());
}

#[test]
fn truncated_and_damaged_streams_never_panic() {
    let streams = [
        (hex(v::VERTEX_V0_NOISE), Mode::Attributes, 40, 8),
        (hex(v::VERTEX_V1_NOISE), Mode::Attributes, 40, 8),
        (hex(v::TRIANGLES_GRID_U16), Mode::Triangles, 384, 2),
        (hex(v::SEQUENCE_U32), Mode::Indices, 100, 4),
    ];
    for (stream, mode, count, stride) in streams {
        for len in 0..stream.len() {
            let _ = decode_gltf_buffer(&stream[..len], count, stride, mode, Filter::None);
        }
        for at in 0..stream.len() {
            for flip in [0x01, 0x80, 0xff] {
                let mut damaged = stream.clone();
                damaged[at] ^= flip;
                let _ = decode_gltf_buffer(&damaged, count, stride, mode, Filter::None);
            }
        }
    }
}

#[test]
fn modes_and_filters_read_their_glb_names() {
    assert_eq!(Mode::from_name("TRIANGLES"), Some(Mode::Triangles));
    assert_eq!(Mode::from_name("STRIP"), None);
    assert_eq!(Filter::from_name("COLOR"), Some(Filter::Color));
    assert_eq!(Filter::from_name("NONE"), Some(Filter::None));
    assert_eq!(Filter::from_name("SPIN"), None);
}
