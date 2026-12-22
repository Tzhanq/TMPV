//! 最小 PNG 编码（RGBA8、无压缩 DEFLATE 存储块）。
//!
//! 只为进度条缩略图预览把软件渲染帧变成 PNG 字节，不引入图片库
//! 依赖拖慢启动；缩略图尺寸有界（≤320px），存储块体积可接受。
//! 截图/导出走 libmpv 自己的 screenshot-to-file，不用这里。

/// 把 RGBA8 缓冲编码为 PNG 字节。`rgba.len()` 必须 ≥ width*height*4，
/// 多余部分忽略；尺寸为 0 时返回空 Vec（调用方应先判尺寸）。
pub(crate) fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let row_bytes = width as usize * 4;
    if rgba.len() < row_bytes * height as usize {
        return Vec::new();
    }
    // 原始扫描线：每行前置过滤器字节 0（None）。
    let mut raw = Vec::with_capacity((row_bytes + 1) * height as usize);
    for row in 0..height as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[row * row_bytes..(row + 1) * row_bytes]);
    }
    let mut png = Vec::with_capacity(raw.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8bit RGBA、无交织
    write_chunk(&mut png, b"IHDR", &ihdr);
    write_chunk(&mut png, b"IDAT", &zlib_stored(&raw));
    write_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

/// zlib 流：2 字节头 + DEFLATE 存储块（每块 ≤65535）+ Adler32。
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 6);
    out.extend_from_slice(&[0x78, 0x01]); // 无/低压缩，校验位合法
    if data.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    } else {
        let mut chunks = data.chunks(65535).peekable();
        while let Some(chunk) = chunks.next() {
            let last = chunks.peek().is_none();
            out.push(u8::from(last)); // BFINAL，BTYPE=00（存储），已字节对齐
            let len = chunk.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(chunk);
        }
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_header_and_determinism_20_times() {
        let rgba: Vec<u8> = (0..64 * 48 * 4).map(|i| (i % 251) as u8).collect();
        let first = encode_png_rgba(64, 48, &rgba);
        assert_eq!(&first[..8], b"\x89PNG\r\n\x1a\n");
        // IHDR：长度(4)+类型(4) 后是宽高大端。
        assert_eq!(&first[8..12], &13u32.to_be_bytes());
        assert_eq!(&first[12..16], b"IHDR");
        assert_eq!(&first[16..20], &64u32.to_be_bytes());
        assert_eq!(&first[20..24], &48u32.to_be_bytes());
        assert!(first.windows(4).any(|w| w == b"IDAT"));
        assert!(first.windows(4).any(|w| w == b"IEND"));
        // 连测 20 次：同输入同输出，逐字节恒定。
        for _ in 0..20 {
            assert_eq!(encode_png_rgba(64, 48, &rgba), first);
        }
    }

    #[test]
    fn png_rejects_bad_input() {
        assert!(encode_png_rgba(0, 10, &[0; 400]).is_empty());
        assert!(encode_png_rgba(10, 0, &[0; 400]).is_empty());
        assert!(encode_png_rgba(10, 10, &[0; 10]).is_empty());
    }

    #[test]
    fn crc_and_adler_known_values() {
        // CRC32("123456789") 与 Adler32("Wikipedia") 为公开校验值。
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        for _ in 0..20 {
            assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        }
    }
}
