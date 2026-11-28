//! The index codecs: triangle lists coded against two small fifos (recent
//! edges and recent vertices), and plain index sequences coded as zigzag
//! deltas against one of two running values.

use super::{DecodeError, Reader, dezig, output_size};

/// The decoder state of a triangle list.
struct Triangles {
    /// The format version: 0 reads the vertex fifo for codes 13 and 14,
    /// 1 uses them for `last - 1` and `last + 1`.
    version: u8,
    /// The next never seen vertex.
    next: u32,
    /// The last free (delta coded) index.
    last: u32,
    edges: [u32; 32],
    vertices: [u32; 16],
}

impl Triangles {
    fn push_vertex(&mut self, v: u32) {
        self.vertices.copy_within(0..15, 1);
        self.vertices[0] = v;
    }

    fn push_edge(&mut self, v: u32) {
        self.edges.copy_within(0..31, 1);
        self.edges[0] = v;
    }

    fn fresh(&mut self) -> u32 {
        let v = self.next;
        self.next = self.next.wrapping_add(1);
        v
    }

    fn free(&mut self, reader: &mut Reader<'_>) -> Result<u32, DecodeError> {
        let delta = dezig(reader.leb128()?);
        self.last = self.last.wrapping_add_signed(delta);
        Ok(self.last)
    }

    /// A triangle that continues an edge in the edge fifo.
    fn edge_triangle(
        &mut self,
        edge: usize,
        code: u8,
        reader: &mut Reader<'_>,
    ) -> Result<[u32; 3], DecodeError> {
        let a = self.edges[edge * 2];
        let b = self.edges[edge * 2 + 1];
        let c = match code {
            0 => {
                let c = self.fresh();
                self.push_vertex(c);
                c
            }
            13 | 14 if self.version == 1 => {
                self.last = self
                    .last
                    .wrapping_add_signed(if code == 13 { -1 } else { 1 });
                let c = self.last;
                self.push_vertex(c);
                c
            }
            15 => {
                let c = self.free(reader)?;
                self.push_vertex(c);
                c
            }
            _ => self.vertices[usize::from(code)],
        };
        // Fifo pushes happen backwards.
        for v in [b, c, c, a] {
            self.push_edge(v);
        }
        Ok([a, b, c])
    }

    /// A triangle that starts a new edge: fresh, recent or free corners.
    fn new_triangle(
        &mut self,
        code: u8,
        aux: &[u8],
        reader: &mut Reader<'_>,
    ) -> Result<[u32; 3], DecodeError> {
        let (a, b, c);
        if code < 0x0e {
            let e = aux[usize::from(code)];
            let (z, w) = (e >> 4, e & 0x0f);
            a = self.fresh();
            b = if z == 0 {
                self.fresh()
            } else {
                self.vertices[usize::from(z) - 1]
            };
            c = if w == 0 {
                self.fresh()
            } else {
                self.vertices[usize::from(w) - 1]
            };
            self.push_vertex(a);
            if z == 0 {
                self.push_vertex(b);
            }
            if w == 0 {
                self.push_vertex(c);
            }
        } else {
            let e = reader.byte()?;
            if e == 0 {
                self.next = 0;
            }
            let (z, w) = (e >> 4, e & 0x0f);
            a = if code == 0x0e {
                self.fresh()
            } else {
                self.free(reader)?
            };
            b = self.corner(z, reader)?;
            c = self.corner(w, reader)?;
            self.push_vertex(a);
            if z == 0 || z == 0x0f {
                self.push_vertex(b);
            }
            if w == 0 || w == 0x0f {
                self.push_vertex(c);
            }
        }
        for v in [a, b, b, c, c, a] {
            self.push_edge(v);
        }
        Ok([a, b, c])
    }

    /// A corner of a free triangle: fresh (0), free (15) or recent.
    fn corner(&mut self, code: u8, reader: &mut Reader<'_>) -> Result<u32, DecodeError> {
        Ok(match code {
            0 => self.fresh(),
            0x0f => self.free(reader)?,
            z => self.vertices[usize::from(z) - 1],
        })
    }
}

/// Writes `index` as a little endian integer of `stride` (2 or 4) bytes.
fn put(out: &mut Vec<u8>, index: u32, stride: usize) {
    if stride == 2 {
        out.extend_from_slice(&(index as u16).to_le_bytes());
    } else {
        out.extend_from_slice(&index.to_le_bytes());
    }
}

fn check_stride(stride: usize) -> Result<(), DecodeError> {
    if stride == 2 || stride == 4 {
        Ok(())
    } else {
        Err(DecodeError::BadStride(stride))
    }
}

fn header(source: &[u8], base: u8) -> Result<u8, DecodeError> {
    match source.first() {
        Some(b) if b & 0xf0 == base && b & 0x0f <= 1 => Ok(b & 0x0f),
        Some(b) => Err(DecodeError::BadHeader(*b)),
        None => Err(DecodeError::Truncated),
    }
}

/// Decodes a triangle list (header `0xe0` or `0xe1`).
pub(super) fn decode_triangles(
    source: &[u8],
    count: usize,
    stride: usize,
) -> Result<Vec<u8>, DecodeError> {
    check_stride(stride)?;
    let version = header(source, 0xe0)?;
    if !count.is_multiple_of(3) {
        return Err(DecodeError::BadCount(count));
    }
    let triangles = count / 3;
    let total = output_size(count, stride)?;
    // One code byte per triangle, then the data, then 16 bytes of codeaux.
    let aux_start = source
        .len()
        .checked_sub(16)
        .filter(|start| *start > triangles)
        .ok_or(DecodeError::Truncated)?;
    let codes = &source[1..=triangles];
    let aux = &source[aux_start..];
    let mut reader = Reader::new(&source[..aux_start], 1 + triangles);
    let mut state = Triangles {
        version,
        next: 0,
        last: 0,
        edges: [0; 32],
        vertices: [0; 16],
    };
    let mut out = Vec::with_capacity(total);
    for &code in codes {
        let (b0, b1) = (code >> 4, code & 0x0f);
        let corners = if b0 < 0x0f {
            state.edge_triangle(usize::from(b0), b1, &mut reader)?
        } else {
            state.new_triangle(b1, aux, &mut reader)?
        };
        for index in corners {
            put(&mut out, index, stride);
        }
    }
    reader.finish()?;
    Ok(out)
}

/// Decodes an index sequence (header `0xd0` or `0xd1`).
pub(super) fn decode_sequence(
    source: &[u8],
    count: usize,
    stride: usize,
) -> Result<Vec<u8>, DecodeError> {
    check_stride(stride)?;
    header(source, 0xd0)?;
    let total = output_size(count, stride)?;
    // At least one byte per index.
    if source.len() - 1 < count {
        return Err(DecodeError::Truncated);
    }
    let mut reader = Reader::new(source, 1);
    let mut last = [0u32; 2];
    let mut out = Vec::with_capacity(total);
    for _ in 0..count {
        let v = reader.leb128()?;
        let slot = &mut last[(v & 1) as usize];
        *slot = slot.wrapping_add_signed(dezig(v >> 1));
        put(&mut out, *slot, stride);
    }
    // The encoder ends the stream with four bytes of padding.
    match source.len() - reader.pos {
        0 | 4 => Ok(out),
        _ => Err(DecodeError::BadLength),
    }
}
