//! A minimal PNG writer: 8-bit RGBA or RGB, deflate-stored (no
//! compression), so it needs no crate. Used for the app icons Open in ▸
//! shows (`open_with`) and the CLI's image fixtures.

/// An RGBA PNG with `pixel(x, y)` for each pixel.
pub fn rgba(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    encode(width, height, true, b"", pixel)
}

/// A PNG of `pixel(x, y)`: RGBA with `alpha`, else RGB (alpha dropped),
/// with a `tEXt` chunk of `text` (`keyword\0text`) unless it is empty.
pub fn encode(
    width: u32,
    height: u32,
    alpha: bool,
    text: &[u8],
    pixel: impl Fn(u32, u32) -> [u8; 4],
) -> Vec<u8> {
    let channels: usize = if alpha { 4 } else { 3 };
    let mut raw = Vec::with_capacity(height as usize * (width as usize * channels + 1));
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.extend_from_slice(&pixel(x, y)[..channels]);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65_535).peekable();
    while let Some(block) = chunks.next() {
        zlib.push(u8::from(chunks.peek().is_none()));
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    if raw.is_empty() {
        zlib.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, if alpha { 6 } else { 2 }, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    if !text.is_empty() {
        chunk(&mut out, b"tEXt", text);
    }
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_match_known_values() {
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn writes_a_well_formed_rgba_png() {
        let png = rgba(2, 1, |x, _| [x as u8 * 255, 0, 0, 128]);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        // IHDR: 2 × 1, 8 bits, colour type 6 (RGBA).
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[16..24], &[0, 0, 0, 2, 0, 0, 0, 1]);
        assert_eq!(&png[24..26], &[8, 6]);
        assert!(png.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]));
        // The stored row: filter byte, then the two pixels.
        let row = [0u8, 0, 0, 0, 128, 255, 0, 0, 128];
        assert!(png.windows(row.len()).any(|w| w == row));
    }
}
