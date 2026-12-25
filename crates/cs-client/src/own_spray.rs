//! The spray chosen in the options. The original writes it as `tempdecal.wad` into the folder of the
//! game; here it lies with the settings of this client and counts before the file of the game.

use cs_assets::hpak::validate_spray_wad;
use cs_vfs::Vfs;

pub const FILE: &str = "tempdecal.wad";
/// The most a server takes.
const MAX_BYTES: usize = 65536;
const LAYER: &str = "own_spray";

/// Puts the player's file before that of the game. `false` if it is no spray.
pub fn mount(vfs: &mut Vfs, wad: Vec<u8>) -> bool {
    validate_spray_wad(&wad, MAX_BYTES).is_ok()
        && vfs
            .mount_mod_assets(LAYER, [(FILE.to_string(), wad)])
            .is_ok()
}

/// The file as text, for a place that keeps only text.
pub fn to_text(wad: &[u8]) -> String {
    wad.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn from_text(text: &str) -> Option<Vec<u8>> {
    let digits = text.trim().as_bytes();
    let (pairs, rest) = digits.as_chunks::<2>();
    let byte = |pair: &[u8; 2]| u8::from_str_radix(str::from_utf8(pair).ok()?, 16).ok();
    rest.is_empty().then(|| pairs.iter().map(byte).collect())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_comes_back_from_its_text() {
        let wad = [0, 1, 0x7f, 0xff];
        assert_eq!(to_text(&wad), "00017fff");
        assert_eq!(from_text("00017fff\n").unwrap(), wad);
        for other in ["0", "0x", "żż"] {
            assert_eq!(from_text(other), None, "{other}");
        }
    }
}
