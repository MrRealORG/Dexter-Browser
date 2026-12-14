//! Minimal PNG writer and reader for frames (D06).
//!
//! The writer emits RGBA8 images with filter type 0 on every row and a zlib
//! stream made of stored (uncompressed) deflate blocks, so it needs no
//! compression code. Files are larger than compressed PNGs but are valid
//! for every PNG reader. CRC-32 (PNG chunks) and Adler-32 (zlib) are the
//! standard checksums, used here for integrity only. The reader accepts
//! exactly what the writer produces (it is used by tests and tools).

fn crc32(data: &[&[u8]]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (n, e) in t.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *e = c;
        }
        t
    });
    let mut c = 0xFFFF_FFFFu32;
    for part in data {
        for &b in *part {
            c = t[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
        }
    }
    c ^ 0xFFFF_FFFF
}

fn adler32(rows: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in rows.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

/// Encodes RGBA8 pixels (`width * height * 4` bytes, rows top to bottom).
///
/// # Panics
///
/// If `pixels` has the wrong length.
pub fn encode_rgba(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let stride = width as usize * 4;
    assert_eq!(pixels.len(), stride * height as usize, "pixel buffer size");
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for row in pixels.chunks_exact(stride.max(1)).take(height as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    if stride == 0 {
        raw.resize(height as usize, 0);
    }
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    if blocks.peek().is_none() {
        z.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(b) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        let len = b.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(b);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Decodes a PNG produced by [`encode_rgba`]: `(width, height, rgba)`.
/// Returns `None` for anything else (other formats, compressed streams,
/// bad checksums).
pub fn decode_stored_rgba(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let rest = data.strip_prefix(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..])?;
    let mut p = rest;
    let (mut w, mut h) = (0u32, 0u32);
    let mut z = Vec::new();
    loop {
        if p.len() < 12 {
            return None;
        }
        let len = u32::from_be_bytes(p[0..4].try_into().ok()?) as usize;
        let kind: [u8; 4] = p[4..8].try_into().ok()?;
        let body = p.get(8..8 + len)?;
        let crc = u32::from_be_bytes(p.get(8 + len..12 + len)?.try_into().ok()?);
        if crc32(&[&kind, body]) != crc {
            return None;
        }
        match &kind {
            b"IHDR" => {
                w = u32::from_be_bytes(body.get(0..4)?.try_into().ok()?);
                h = u32::from_be_bytes(body.get(4..8)?.try_into().ok()?);
                if body.get(8..13)? != [8, 6, 0, 0, 0] {
                    return None;
                }
            }
            b"IDAT" => z.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        p = &p[12 + len..];
    }
    let mut q = z.get(2..)?;
    let mut raw = Vec::new();
    loop {
        let last = *q.first()? & 1 == 1;
        if q.first()? & 0b110 != 0 {
            return None;
        }
        let len = u16::from_le_bytes(q.get(1..3)?.try_into().ok()?) as usize;
        raw.extend_from_slice(q.get(5..5 + len)?);
        q = &q[5 + len..];
        if last {
            break;
        }
    }
    if adler32(&raw).to_be_bytes() != q.get(0..4)? {
        return None;
    }
    let stride = w as usize * 4;
    let mut px = Vec::with_capacity(stride * h as usize);
    for row in raw.chunks(stride + 1).take(h as usize) {
        if row.first() != Some(&0) || row.len() != stride + 1 {
            return None;
        }
        px.extend_from_slice(&row[1..]);
    }
    (px.len() == stride * h as usize).then_some((w, h, px))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_and_adler_known_values() {
        assert_eq!(crc32(&[b"123456789"]), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn round_trip_including_multi_block() {
        for (w, h) in [(1u32, 1u32), (3, 2), (300, 100)] {
            let px: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 251) as u8).collect();
            let png = encode_rgba(w, h, &px);
            assert_eq!(decode_stored_rgba(&png), Some((w, h, px)));
        }
    }
}
