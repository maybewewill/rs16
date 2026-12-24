//! What `hpklist`, `hpkval`, `hpkremove` and `hpkextract` say, for the server and the client
//! (`hw.dll` `0x101caab0`, `0x101cba50`, `0x101cb250`, `0x101ca1e0`). The caller brings the file
//! and writes what comes back.

use std::fmt::Write;

use crate::hpak::{HPAK_HEADER_BYTES, HPAK_MAX_ENTRIES, HpakArchive, HpakLump};

/// The MD5 of a lump and how a digest is written.
#[derive(Clone, Copy)]
pub struct Digest {
    pub of: fn(&[u8]) -> [u8; 16],
    pub hex: fn(&[u8; 16]) -> String,
}

/// The file name of what was typed: `.hpk` is added, and nothing leaves the game folder.
pub fn file_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.contains(['/', '\\', ':', '\0']) || trimmed.contains("..") {
        return None;
    }
    if trimmed.to_ascii_lowercase().ends_with(".hpk") {
        Some(trimmed.to_string())
    } else {
        Some(format!("{trimmed}.hpk"))
    }
}

fn type_name(res_type: u8) -> &'static str {
    match res_type {
        0 => "sound",
        1 => "skin",
        2 => "model",
        3 => "decal",
        4 => "generic",
        5 => "event",
        _ => "unknown",
    }
}

/// The archive in `bytes`, or the lines that tell why there is none. `who` names the command in
/// the version line.
fn open(name: &str, bytes: Option<&[u8]>, who: &str) -> Result<HpakArchive, String> {
    let Some(bytes) = bytes else {
        return Err(format!("ERROR: couldn't open {name}.\n"));
    };
    if bytes.len() < 4 || &bytes[..4] != b"HPAK" {
        return Err(format!("{name} is not an HPAK file\n"));
    }
    HpakArchive::parse(bytes).map_err(|_| match entry_count(bytes) {
        Some(n) if n < 1 || n > HPAK_MAX_ENTRIES as i32 => {
            format!("ERROR: HPAK had bogus # of directory entries:  {n}\n")
        }
        _ => format!("{who}:  version mismatch\n"),
    })
}

/// The directory's entry count of a version 1 file.
fn entry_count(bytes: &[u8]) -> Option<i32> {
    let word = |at: usize| Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if word(4)? != 1 {
        return None;
    }
    let directory = usize::try_from(word(HPAK_HEADER_BYTES - 4)?).ok()?;
    word(directory)
}

fn line(out: &mut String, i: usize, lump: &HpakLump) {
    let kb = lump.data.len() as f64 / 1024.0;
    let _ = write!(
        out,
        "{}: {:>10} {:.2}K {}",
        i + 1,
        type_name(lump.resource.res_type),
        kb,
        lump.resource.filename
    );
}

fn head(out: &mut String, archive: &HpakArchive) {
    let _ = writeln!(out, "# of Entries:  {}", archive.lumps.len());
    out.push_str("# Type Size FileName : MD5 Hash\n");
}

/// `hpklist`.
pub fn list(name: &str, bytes: Option<&[u8]>, digest: Digest) -> String {
    let mut out = format!("Contents for {name}.\n");
    match open(name, bytes, "HPAK_List") {
        Err(why) => out.push_str(&why),
        Ok(archive) => {
            head(&mut out, &archive);
            for (i, lump) in archive.lumps.iter().enumerate() {
                line(&mut out, i, lump);
                let _ = writeln!(out, "\n  :  {}", (digest.hex)(&lump.resource.md5));
            }
        }
    }
    out
}

/// `hpkval`.
pub fn validate(name: &str, bytes: Option<&[u8]>, digest: Digest) -> String {
    let mut out = format!("Validating {name}.\n");
    match open(name, bytes, "hpkval") {
        Err(why) => out.push_str(&why),
        Ok(archive) => {
            head(&mut out, &archive);
            for (i, lump) in archive.lumps.iter().enumerate() {
                let stored = (digest.hex)(&lump.resource.md5);
                let actual = (digest.hex)(&(digest.of)(&lump.data));
                line(&mut out, i, lump);
                out.push_str(":  ");
                if stored == actual {
                    out.push_str(" OK\n");
                } else {
                    let _ = write!(
                        out,
                        " MISMATCHED\n--------------------\n File  :  {stored}\n Actual:  {actual}\n"
                    );
                }
            }
        }
    }
    out
}

/// What `hpkremove` wants done with the file.
#[derive(Debug, Default)]
pub struct Removal {
    pub text: String,
    /// The MD5 of the lump that left.
    pub removed: Option<[u8; 16]>,
    /// The new file; `Some(None)`: the last lump left and the file goes.
    pub file: Option<Option<Vec<u8>>>,
}

/// `hpkremove <hpk> <index>`, the index counting from 1.
pub fn remove(name: &str, index: i32, bytes: Option<&[u8]>) -> Removal {
    let say = |text: String| Removal {
        text,
        ..Removal::default()
    };
    let Some(bytes) = bytes else {
        return say(format!(
            "Error:  couldn't open HPAK file {name} for removal.\n"
        ));
    };
    let Ok(mut archive) = HpakArchive::parse(bytes) else {
        return say("ERROR: HPAK version outdated\n".into());
    };
    if index < 1 || index as usize > archive.lumps.len() {
        return say(format!("Could not locate resource {index} in {name}\n"));
    }
    let lump = archive.lumps.remove(index as usize - 1);
    let removed = Some(lump.resource.md5);
    if archive.lumps.is_empty() {
        return Removal {
            text: format!("Removing final lump from HPAK, deleting HPAK:\n  {name}\n"),
            removed,
            file: Some(None),
        };
    }
    match archive.to_bytes() {
        Ok(new) => Removal {
            text: format!("Removing {} from HPAK {name}.\n", lump.resource.filename),
            removed,
            file: Some(Some(new)),
        },
        Err(_) => Removal {
            text: format!("ERROR: couldn't create {name}.\n"),
            removed,
            file: None,
        },
    }
}

/// `hpkextract <hpkname> [all | single index]`, the index counting from 0 (`0x101c7e99`). With
/// the text come the files of `hpklmps`.
pub fn extract(name: &str, target: &str, bytes: Option<&[u8]>) -> (String, Vec<(String, Vec<u8>)>) {
    let all = target.eq_ignore_ascii_case("all");
    let single: i32 = if all {
        -1
    } else {
        target.trim().parse().unwrap_or(0)
    };
    let mut out = if all {
        format!("Extracting all lumps from {name}.\n")
    } else {
        format!("Extracting lump {single} from {name}\n")
    };
    let mut files = Vec::new();
    match open(name, bytes, "hpkextract") {
        Err(why) => out.push_str(&why),
        Ok(archive) => {
            head(&mut out, &archive);
            for (i, lump) in archive.lumps.iter().enumerate() {
                if !all && i as i32 != single {
                    continue;
                }
                out.push_str("Extracting ");
                line(&mut out, i, lump);
                out.push('\n');
                files.push((format!("lmp{i:04}.wad"), lump.data.clone()));
            }
        }
    }
    (out, files)
}
