//! GLBs made to hurt: lengths and counts the file claims without
//! backing them. Each must be an error, never a panic and never an
//! allocation of what the file asks for.

use serde_json::{Value, json};

use crate::meshopt::write_glb;
use crate::meshopt::{DecodeError, MAX_UNPACKED, UnpackError, unpack_glb, unpack_within};

const EXT: &str = "EXT_meshopt_compression";

/// A version 1 vertex stream of `count` elements of four bytes that
/// decodes to zeros: one control byte per block of 256 elements, so a few
/// bytes stand for a thousand times as many.
fn expanding_stream(count: usize) -> Vec<u8> {
    let mut stream = vec![0xa1];
    stream.extend(std::iter::repeat_n(0xaa, count.div_ceil(256)));
    // The first element and the channel modes (24 bytes at least).
    stream.extend_from_slice(&[0; 24]);
    stream
}

/// A GLB whose buffer holds `bin` and whose views are `views`.
fn model(views: Vec<Value>, bin: &[u8]) -> Vec<u8> {
    write_glb(
        &json!({
            "asset": { "version": "2.0" },
            "extensionsUsed": [EXT],
            "extensionsRequired": [EXT],
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": views,
        }),
        bin,
    )
}

/// A compressed view over `length` bytes at `at` that decodes `count`
/// elements of `stride` bytes and says its own length is `declared`.
fn compressed(at: usize, length: usize, count: usize, stride: usize, declared: u64) -> Value {
    json!({
        "buffer": 0, "byteOffset": 0, "byteLength": declared,
        "extensions": { EXT: {
            "buffer": 0, "byteOffset": at, "byteLength": length,
            "byteStride": stride, "count": count, "mode": "ATTRIBUTES", "filter": "NONE"
        } }
    })
}

#[test]
fn the_expanding_stream_decodes_to_zeros() {
    let stream = expanding_stream(1024);
    let views = vec![compressed(0, stream.len(), 1024, 4, 4096)];
    let out = unpack_glb(&model(views, &stream))
        .expect("unpacks")
        .expect("compressed");
    assert!(out.len() > 4096);
}

#[test]
fn a_view_that_promises_an_enormous_length_is_refused() {
    let stream = expanding_stream(256);
    for declared in [1u64 << 62, u64::MAX, 1 << 32, 1024 + 17] {
        let views = vec![compressed(0, stream.len(), 256, 4, declared)];
        let result = unpack_glb(&model(views, &stream));
        assert_eq!(
            result,
            Err(UnpackError::Invalid {
                view: 0,
                reason: "the view's length is more than its elements need",
            }),
            "declared {declared}"
        );
    }
}

#[test]
fn a_little_padding_in_a_views_length_is_kept() {
    let stream = expanding_stream(256);
    let views = vec![compressed(0, stream.len(), 256, 4, 1024 + 8)];
    let out = unpack_glb(&model(views, &stream))
        .expect("unpacks")
        .expect("compressed");
    let root: Value = {
        let json_len = u32::from_le_bytes([out[12], out[13], out[14], out[15]]) as usize;
        serde_json::from_slice(&out[20..20 + json_len]).expect("json")
    };
    assert_eq!(root["bufferViews"][0]["byteLength"], json!(1032));
}

#[test]
fn counts_and_strides_that_overflow_or_pass_the_limit_are_refused() {
    let stream = expanding_stream(256);
    for (count, stride) in [
        (usize::MAX / 2, 4),
        (4, usize::MAX / 2),
        (usize::MAX, usize::MAX),
    ] {
        let views = vec![compressed(0, stream.len(), count, stride, 16)];
        let result = unpack_glb(&model(views, &stream));
        assert_eq!(
            result,
            Err(UnpackError::Decode {
                view: 0,
                error: DecodeError::BadCount(count)
            }),
            "{count} x {stride}"
        );
    }
    // Fits in a usize, not in the limit: refused before any decoding.
    let views = vec![compressed(0, stream.len(), 1 << 31, 4, 16)];
    assert_eq!(
        unpack_glb(&model(views, &stream)),
        Err(UnpackError::TooLarge {
            limit: MAX_UNPACKED
        })
    );
    assert_eq!(MAX_UNPACKED, 512 << 20);
}

#[test]
fn views_that_each_fit_but_not_together_are_refused() {
    // Four views of 400,000 bytes against a limit of one MiB: the third
    // one goes over, and nothing past it is decoded.
    let stream = expanding_stream(100_000);
    let view = compressed(0, stream.len(), 100_000, 4, 400_000);
    let three = model(vec![view.clone(), view.clone(), view.clone()], &stream);
    let two = model(vec![view.clone(), view.clone()], &stream);
    assert!(unpack_within(&two, 1 << 20).expect("two fit").is_some());
    assert_eq!(
        unpack_within(&three, 1 << 20),
        Err(UnpackError::TooLarge { limit: 1 << 20 })
    );
}

#[test]
fn plain_views_over_the_same_bytes_count_each_time() {
    // One 600 KB chunk read by ten views is six MB once unpacked.
    let stream = expanding_stream(256);
    let mut bin = vec![7u8; 600_000];
    let at = bin.len();
    bin.extend_from_slice(&stream);
    let plain = json!({ "buffer": 0, "byteOffset": 0, "byteLength": 600_000 });
    let mut views = vec![compressed(at, stream.len(), 256, 4, 1024)];
    views.extend(std::iter::repeat_n(plain, 10));
    assert_eq!(
        unpack_within(&model(views, &bin), 2 << 20),
        Err(UnpackError::TooLarge { limit: 2 << 20 })
    );
}

#[test]
fn the_too_large_message_names_the_limit_used() {
    let clip = UnpackError::TooLarge { limit: 64 << 20 }.to_string();
    assert!(clip.contains("(64 MiB)"), "{clip}");
    let model = UnpackError::TooLarge {
        limit: MAX_UNPACKED,
    }
    .to_string();
    assert!(model.contains("(512 MiB)"), "{model}");
}

#[test]
fn a_plain_view_longer_than_the_file_is_refused() {
    let stream = expanding_stream(256);
    let views = vec![
        compressed(0, stream.len(), 256, 4, 1024),
        json!({ "buffer": 0, "byteOffset": 0, "byteLength": 1u64 << 62 }),
    ];
    assert!(matches!(
        unpack_glb(&model(views, &stream)),
        Err(UnpackError::Invalid { view: 1, .. })
    ));
}
