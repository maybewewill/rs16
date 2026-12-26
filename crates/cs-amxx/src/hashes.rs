//! `hash_string`, `hash_file`, `md5` and `md5_file`.

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::table::StateFn;
use crate::vm::AmxError;

const ROUND_CONSTANTS: [u64; 24] = [
    0x0000_0000_0000_0001,
    0x0000_0000_0000_8082,
    0x8000_0000_0000_808A,
    0x8000_0000_8000_8000,
    0x0000_0000_0000_808B,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8009,
    0x0000_0000_0000_008A,
    0x0000_0000_0000_0088,
    0x0000_0000_8000_8009,
    0x0000_0000_8000_000A,
    0x0000_0000_8000_808B,
    0x8000_0000_0000_008B,
    0x8000_0000_0000_8089,
    0x8000_0000_0000_8003,
    0x8000_0000_0000_8002,
    0x8000_0000_0000_0080,
    0x0000_0000_0000_800A,
    0x8000_0000_8000_000A,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8080,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8008,
];

/// Rotation and target lane of the rho and pi steps, along their cycle.
const RHO_PI: [(u32, usize); 24] = [
    (1, 10),
    (3, 7),
    (6, 11),
    (10, 17),
    (15, 18),
    (21, 3),
    (28, 5),
    (36, 16),
    (45, 8),
    (55, 21),
    (2, 24),
    (14, 4),
    (27, 15),
    (41, 23),
    (56, 19),
    (8, 13),
    (25, 12),
    (43, 2),
    (62, 20),
    (18, 14),
    (39, 22),
    (61, 9),
    (20, 6),
    (44, 1),
];

/// Keccak-f[1600] (FIPS 202, 3.3).
fn permute(a: &mut [u64; 25]) {
    for rc in ROUND_CONSTANTS {
        let c: [u64; 5] = std::array::from_fn(|x| (0..5).fold(0, |v, y| v ^ a[x + 5 * y]));
        for (i, lane) in a.iter_mut().enumerate() {
            let x = i % 5;
            *lane ^= c[(x + 4) % 5] ^ c[(x + 1) % 5].rotate_left(1);
        }
        let mut last = a[1];
        for (rotation, target) in RHO_PI {
            last = std::mem::replace(&mut a[target], last.rotate_left(rotation));
        }
        for row in a.as_chunks_mut::<5>().0 {
            let old = *row;
            for x in 0..5 {
                row[x] = old[x] ^ (!old[(x + 1) % 5] & old[(x + 2) % 5]);
            }
        }
        a[0] ^= rc;
    }
}

/// SHA-3 (`suffix` 6) or the older Keccak (`suffix` 1) with `bits` of output.
fn keccak(data: &[u8], bits: usize, suffix: u8) -> Vec<u8> {
    let rate = 200 - bits / 4;
    let mut padded = data.to_vec();
    padded.push(suffix);
    padded.resize(padded.len().next_multiple_of(rate), 0);
    if let Some(last) = padded.last_mut() {
        *last |= 0x80;
    }
    let mut state = [0u64; 25];
    for block in padded.chunks_exact(rate) {
        for (i, b) in block.iter().enumerate() {
            state[i / 8] ^= u64::from(*b) << (8 * (i % 8));
        }
        permute(&mut state);
    }
    let bytes = state.iter().flat_map(|l| l.to_le_bytes());
    bytes.take(bits / 8).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `HashType` of `amxconst.inc`.
fn hash(kind: i32, data: &[u8]) -> Option<String> {
    Some(match kind {
        0 => format!("{:08x}", crc32fast::hash(data)),
        1 => hex(&Md5::digest(data)),
        2 => hex(&Sha1::digest(data)),
        3 => hex(&Sha256::digest(data)),
        4 => hex(&keccak(data, 224, 6)),
        5 => hex(&keccak(data, 256, 6)),
        6 => hex(&keccak(data, 384, 6)),
        7 => hex(&keccak(data, 512, 6)),
        8 => hex(&keccak(data, 224, 1)),
        9 => hex(&keccak(data, 256, 1)),
        10 => hex(&keccak(data, 384, 1)),
        11 => hex(&keccak(data, 512, 1)),
        _ => return None,
    })
}

/// The names of the hashes for plugins in other languages, in the order of `HashType`.
pub const HASHES: [&str; 12] = [
    "crc32",
    "md5",
    "sha1",
    "sha256",
    "sha3_224",
    "sha3_256",
    "sha3_384",
    "sha3_512",
    "keccak_224",
    "keccak_256",
    "keccak_384",
    "keccak_512",
];

/// The hash of this name in hexadecimal digits; `None` if there is no such one.
pub fn hash_by_name(name: &str, data: &[u8]) -> Option<String> {
    let kind = HASHES.iter().position(|h| h.eq_ignore_ascii_case(name))?;
    hash(kind as i32, data)
}

const MD5: i32 = 1;

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("hash_string", |_, vm, p| {
        let text = hash(vm.param(p, 2)?, &vm.param_bytes(p, 1)?).unwrap_or_default();
        let (out, max) = (vm.param(p, 3)?, vm.param(p, 4)?.max(0) as usize);
        Ok(vm.set_bytes(out, text.as_bytes(), max)? as i32)
    }),
    ("hash_file", |s, vm, p| {
        let path = vm.param_string(p, 1)?;
        let Some(data) = s.fs().read(&path) else {
            return Err(AmxError::Native(format!("Cannot open file \"{path}\"")));
        };
        let text = hash(vm.param(p, 2)?, &data).unwrap_or_default();
        let (out, max) = (vm.param(p, 3)?, vm.param(p, 4)?.max(0) as usize);
        Ok(vm.set_bytes(out, text.as_bytes(), max)? as i32)
    }),
    ("md5", |_, vm, p| {
        let text = hash(MD5, &vm.param_bytes(p, 1)?).unwrap_or_default();
        let out = vm.param(p, 2)?;
        Ok(vm.set_bytes(out, text.as_bytes(), 32)? as i32)
    }),
    ("md5_file", |s, vm, p| {
        let path = vm.param_string(p, 1)?;
        let Some(data) = s.fs().read(&path) else {
            return Err(AmxError::Native(format!("Cannot open file \"{path}\"")));
        };
        let out = vm.param(p, 2)?;
        let text = hash(MD5, &data).unwrap_or_default();
        Ok(vm.set_bytes(out, text.as_bytes(), 32)? as i32)
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hash_has_its_name() {
        for (name, start) in [
            ("crc32", "00000000"),
            ("MD5", "d41d8cd98f00b204"),
            ("sha3_224", "6b4e03423667dbb7"),
            ("keccak_256", "c5d2460186f7233c"),
        ] {
            assert!(
                hash_by_name(name, b"").unwrap().starts_with(start),
                "{name}"
            );
        }
        assert_eq!(hash_by_name("sha512", b""), None);
        assert_eq!(hash(HASHES.len() as i32, b""), None);
    }

    /// Published values for the empty message and for "abc".
    #[test]
    fn known_hashes() {
        for (kind, data, start) in [
            (0, "123456789", "cbf43926"),
            (1, "abc", "900150983cd24fb0d6963f7d28e17f72"),
            (2, "abc", "a9993e364706816aba3e25717850c26c9cd0d89d"),
            (3, "abc", "ba7816bf8f01cfea"),
            (4, "", "6b4e03423667dbb73b6e15454f0eb1ab"),
            (5, "abc", "3a985da74fe225b2045c172d6bd390bd"),
            (7, "", "a69f73cca23a9ac5c8b567dc185a756e"),
            (9, "", "c5d2460186f7233c927e7db2dcc703c0"),
        ] {
            let got = hash(kind, data.as_bytes()).unwrap();
            assert!(got.starts_with(start), "type {kind}: {got}");
        }
        assert_eq!(hash(12, b""), None);
    }
}
