//! The character set of a page. A message comes as bytes; the browser takes them for the Windows
//! set of Western Europe unless the page names another one.

use cs_proto48::bitbuf::raw_byte;

use super::entities::windows_1252;

/// How far the browser looks for the name of the set.
const LOOK: usize = 1024;

/// Bytes 0x80 to 0xff of code page 1251 (Cyrillic).
const CYRILLIC: &str = "ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏђ‘’“”•–—\u{98}™љ›њќћџ\u{a0}ЎўЈ¤Ґ¦§Ё©Є«¬\u{ad}®Ї°±Ііґµ¶·ё№є»јЅѕї\
    АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя";
/// The same of code page 1250 (Central Europe).
const CENTRAL: &str = "€\u{81}‚\u{83}„…†‡\u{88}‰Š‹ŚŤŽŹ\u{90}‘’“”•–—\u{98}™š›śťžź\u{a0}ˇ˘Ł¤Ą¦§¨©Ş«¬\u{ad}®Ż\
    °±˛ł´µ¶·¸ąş»Ľ˝ľżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";

/// The name behind `charset=` of a `<meta>`.
fn named(page: &str) -> Option<String> {
    let mut end = page.len().min(LOOK);
    while !page.is_char_boundary(end) {
        end -= 1;
    }
    let head = page[..end].to_ascii_lowercase();
    head.split("<meta").skip(1).find_map(|tag| {
        let tag = tag.split('>').next()?;
        let (_, value) = tag.split_once("charset")?;
        let value = value.trim_start().strip_prefix('=')?.trim_start();
        let value = value.trim_start_matches(['"', '\'']);
        let end = value.find(|c: char| c.is_whitespace() || "\"';/".contains(c));
        Some(value[..end.unwrap_or(value.len())].to_string())
    })
}

/// The message as its bytes.
fn bytes(message: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(message.len());
    for c in message.chars() {
        match raw_byte(c) {
            Some(byte) => out.push(byte),
            None => out.extend(c.encode_utf8(&mut [0; 4]).bytes()),
        }
    }
    out
}

pub(super) fn decode(message: &str) -> String {
    if message.is_ascii() {
        return message.to_string();
    }
    let bytes = bytes(message);
    if let Some(text) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        return String::from_utf8_lossy(text).into_owned();
    }
    let other = |set: &str| {
        let char_of = |b: &u8| match b.checked_sub(0x80) {
            Some(at) => set.chars().nth(usize::from(at)).unwrap_or('\u{fffd}'),
            None => char::from(*b),
        };
        bytes.iter().map(char_of).collect()
    };
    match named(message).as_deref() {
        Some("utf-8" | "utf8") => String::from_utf8_lossy(&bytes).into_owned(),
        Some("windows-1251" | "cp1251" | "x-cp1251") => other(CYRILLIC),
        Some("windows-1250" | "cp1250" | "x-cp1250") => other(CENTRAL),
        _ => bytes.iter().map(|b| windows_1252(*b)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_without_a_named_set_is_read_as_the_western_windows_set() {
        assert_eq!(decode("Žlu"), "Å½lu");
        assert_eq!(decode("<meta charset=utf-8>Žlu"), "<meta charset=utf-8>Žlu");
        assert_eq!(decode("\u{feff}Žlu"), "Žlu");
        assert_eq!(decode("plain"), "plain");
    }

    #[test]
    fn bytes_that_are_no_utf_8_are_read_with_the_set_of_the_page() {
        assert_eq!([CYRILLIC, CENTRAL].map(|set| set.chars().count()), [128; 2]);
        let raw = |bytes: &[u8]| -> String {
            let char_of = |b: &u8| match b {
                0x80.. => char::from_u32(0xf700 + u32::from(*b)).unwrap(),
                _ => char::from(*b),
            };
            bytes.iter().map(char_of).collect()
        };
        let page = |name: &str, bytes: &[u8]| {
            let meta =
                format!("<meta http-equiv=Content-Type content='text/html; charset={name}'>");
            decode(&(meta.clone() + &raw(bytes)))[meta.len()..].to_string()
        };
        assert_eq!(page("windows-1251", b"\xcf\xf0\xe8\xe2\xe5\xf2"), "Привет");
        assert_eq!(page("windows-1250", b"\x8elu\x9dou\xe8k\xfd"), "Žluťoučký");
        assert_eq!(page("iso-8859-1", b"\xe9\x80"), "é€");
        // A letter that was cut between two messages is whole again.
        assert_eq!(page("utf-8", "é".as_bytes()), "é");
    }
}
