//! The `snapshot` file: a plain 24-bit bitmap with a 54-byte header, as `hl.exe` writes it.

use std::path::Path;

/// Packs `rows` (4 bytes per pixel, `stride` bytes per row, top row first) into a 24-bit BMP.
pub fn bmp24(rows: &[u8], stride: usize, w: u32, h: u32, bgra: bool) -> Vec<u8> {
    let row_len = (w as usize * 3).next_multiple_of(4);
    let size = row_len * h as usize;
    let mut out = Vec::with_capacity(54 + size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    out.resize(54 + size, 0);
    let src = rows.chunks(stride).take(h as usize);
    for (dst, src) in out[54..].chunks_exact_mut(row_len).rev().zip(src) {
        for (d, s) in dst
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(src.as_chunks::<4>().0)
        {
            *d = if bgra {
                [s[0], s[1], s[2]]
            } else {
                [s[2], s[1], s[0]]
            };
        }
    }
    out
}

pub fn is_bmp(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("bmp"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp24_has_the_retail_header_and_reads_back() {
        let (w, h, stride) = (3u32, 2u32, 16usize);
        let mut rows = vec![0xEE; stride * h as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let v = (y * 10 + x) as u8;
                rows[y * stride + x * 4..][..4].copy_from_slice(&[v, v + 100, v + 200, 255]);
            }
        }
        for bgra in [false, true] {
            let file = bmp24(&rows, stride, w, h, bgra);
            assert_eq!(file.len(), 54 + 12 * 2);
            assert_eq!(&file[..2], b"BM");
            assert_eq!(&file[10..14], &54u32.to_le_bytes());
            assert_eq!(&file[28..30], &24u16.to_le_bytes());
            assert!(file[30..54].iter().all(|&b| b == 0));
            let img = image::load_from_memory(&file).expect("bmp").to_rgb8();
            for (x, y, px) in img.enumerate_pixels() {
                let v = (y * 10 + x) as u8;
                let rgb = [v, v + 100, v + 200];
                let want = if bgra { [rgb[2], rgb[1], rgb[0]] } else { rgb };
                assert_eq!(px.0, want, "{x},{y}");
            }
        }
    }
}
