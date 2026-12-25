//! The picture a player sprays: a logo of the game in one colour, as the file `tempdecal.wad` that
//! servers get (GameUI.dll `0x1002eb70`, `0x1002e1b0`).

use crate::wad::DECAL_MIPTEX_TYPE;

/// The name of the only picture in the file.
const NAME: [u8; 16] = *b"LOGO\0\0\0\0\0\0\0\0\0\0\0\0";
const HEADER: usize = 12;
const PICTURE_HEADER: usize = 40;

/// Makes the file from a bitmap of 256 colours. The pixels stay as they are: a decal takes the
/// index of a pixel as its opacity and the last colour of the palette as that of the picture, so
/// all other colours are black. `None` for a picture that is not 16, 32 or 64 pixels wide and high,
/// as in the original, or no such bitmap.
pub fn spray_wad(bitmap: &[u8], color: [u8; 3]) -> Option<Vec<u8>> {
    let int = |at: usize| {
        let bytes = bitmap.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
    };
    let (pixels, side) = (int(10)?, int(18)?);
    let (planes_and_bits, packed) = (int(26)?, int(30)?);
    let known = [16, 32, 64].contains(&side) && int(22)? == side;
    if !bitmap.starts_with(b"BM") || !known || planes_and_bits >> 16 != 8 || packed != 0 {
        return None;
    }
    let pixels = bitmap.get(pixels..pixels.checked_add(side * side)?)?;
    // A bitmap begins with its last row.
    let rows = pixels.chunks_exact(side).rev();
    let picture: Vec<u8> = rows.flatten().copied().collect();

    let mut lump = NAME.to_vec();
    let number = |to: &mut Vec<u8>, n: usize| to.extend_from_slice(&(n as u32).to_le_bytes());
    number(&mut lump, side);
    number(&mut lump, side);
    let mut at = PICTURE_HEADER;
    for level in 0..4 {
        number(&mut lump, at);
        at += (side >> level) * (side >> level);
    }
    // The smaller ones take every second, fourth and eighth pixel.
    for level in 0..4 {
        for y in (0..side).step_by(1 << level) {
            let row = picture[y * side..][..side].iter();
            lump.extend(row.step_by(1 << level));
        }
    }
    lump.extend_from_slice(&256u16.to_le_bytes());
    lump.resize(lump.len() + 255 * 3, 0);
    lump.extend_from_slice(&color);
    lump.resize(lump.len().next_multiple_of(4), 0);

    let mut wad = b"WAD3".to_vec();
    number(&mut wad, 1);
    number(&mut wad, HEADER + lump.len());
    wad.extend_from_slice(&lump);
    number(&mut wad, HEADER);
    number(&mut wad, lump.len());
    number(&mut wad, lump.len());
    wad.extend_from_slice(&[DECAL_MIPTEX_TYPE, 0, 0, 0]);
    wad.extend_from_slice(&NAME);
    Some(wad)
}

/// A bitmap whose pixel `x, y`, counted from the top, has the index `x + 16 * y`.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn test_logo(side: usize) -> Vec<u8> {
    let mut file = b"BM".to_vec();
    for n in [0, 0, 1078, 40, side, side, 1 | 8 << 16, 0, 0, 0, 0, 0, 0] {
        file.extend_from_slice(&(n as u32).to_le_bytes());
    }
    file.resize(1078, 77);
    for y in (0..side).rev() {
        file.extend((0..side).map(|x| (x + 16 * y) as u8));
    }
    file
}

#[cfg(test)]
mod tests {
    use super::test_logo as bitmap;
    use super::*;
    use crate::hpak::validate_spray_wad;
    use crate::wad::WadArchive;

    #[test]
    fn a_logo_becomes_the_file_of_the_original() {
        let wad = spray_wad(&bitmap(64), [255, 120, 24]).unwrap();
        // As long as every file the original writes for a logo of this size.
        assert_eq!(wad.len(), 6296);
        let info = validate_spray_wad(&wad, 65536).unwrap();
        assert_eq!((info.width, info.height), (64, 64));
        let archive = WadArchive::parse(wad.clone()).unwrap();
        let picture = archive.decode_decal("LOGO").unwrap().unwrap();
        let pixel = |x: usize, y: usize| &picture.rgba[(y * 64 + x) * 4..][..4];
        assert_eq!(pixel(0, 0), [255, 120, 24, 0]);
        assert_eq!(pixel(5, 3), [255, 120, 24, 53]);
        // The second size begins with the pixels 0, 2, 4 of the rows 0 and 2.
        let second = &wad[12 + 40 + 64 * 64..];
        assert_eq!(second[..3], [0, 2, 4]);
        assert_eq!(second[32..35], [32, 34, 36]);
    }

    #[test]
    fn other_pictures_are_no_spray() {
        for side in [16, 32, 64] {
            let wad = spray_wad(&bitmap(side), [0, 0, 0]).unwrap();
            assert!(validate_spray_wad(&wad, 65536).is_ok(), "{side}");
        }
        let mut colors = bitmap(64);
        colors[28] = 24;
        assert_eq!(spray_wad(&colors, [0; 3]), None);
        let mut wide = bitmap(64);
        wide[18] = 32;
        assert_eq!(spray_wad(&wide, [0; 3]), None);
        assert_eq!(spray_wad(&bitmap(128), [0; 3]), None);
        assert_eq!(spray_wad(&bitmap(64)[..5000], [0; 3]), None);
        assert_eq!(spray_wad(b"BM", [0; 3]), None);
    }
}
