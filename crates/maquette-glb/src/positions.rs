//! A primitive's vertex positions as floats, whatever the accessor stores:
//! `KHR_mesh_quantization` (what the meshopt encoders write by default)
//! keeps them as 8 or 16 bit integers, which the glTF reader's
//! `read_positions` does not take, and panics on.

use gltf::accessor::{DataType, Iter};

use crate::math::Vec3;

/// The positions of `prim`, in its node's frame: floats as stored, and
/// normalized integers scaled back to -1..1 or 0..1. Integers that are not
/// normalized are the units the node's scale puts right, so they read as
/// they are. `None` when the primitive has none or its data is not there.
pub(crate) fn read(prim: &gltf::Primitive<'_>, buffers: &[Option<Vec<u8>>]) -> Option<Vec<Vec3>> {
    let accessor = prim.get(&gltf::Semantic::Positions)?;
    let get = |b: gltf::Buffer<'_>| buffers.get(b.index()).and_then(|x| x.as_deref());
    let normalized = accessor.normalized();
    let unit = |max: f32| if normalized { max } else { 1.0 };
    // Signed normalized values never go below -1.
    let scale = |v: [f32; 3], u: f32| {
        [
            (v[0] / u).max(-1.0),
            (v[1] / u).max(-1.0),
            (v[2] / u).max(-1.0),
        ]
    };
    macro_rules! ints {
        ($t:ty, $max:expr) => {{
            let u = unit($max);
            Iter::<[$t; 3]>::new(accessor, get)?
                .map(|v| {
                    let f = [f32::from(v[0]), f32::from(v[1]), f32::from(v[2])];
                    if normalized { scale(f, u) } else { f }
                })
                .collect()
        }};
    }
    Some(match accessor.data_type() {
        DataType::F32 => Iter::<[f32; 3]>::new(accessor, get)?.collect(),
        DataType::I16 => ints!(i16, 32767.0),
        DataType::U16 => ints!(u16, 65535.0),
        DataType::I8 => ints!(i8, 127.0),
        DataType::U8 => ints!(u8, 255.0),
        DataType::U32 => return None,
    })
}
