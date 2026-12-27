//! What texts need: which letters are what, formatting, and the change between texts and bytes.

use crate::bigint::BigInt;
use crate::builtins::Args;
use crate::error::PyError;
use crate::format::{self, Amount, Percent, PercentPiece, Piece, Step};
use crate::number::Num;
use crate::value::{HeapObj, Kind, PyVal};
use crate::vm::{Host, MAX_STR_LEN, PyVm, Res};

/// Where the digits of the scripts begin, each ten in a row.
const ZEROS: [u32; 76] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x10d40, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0,
    0x11650, 0x116c0, 0x116d0, 0x116da, 0x11730, 0x118e0, 0x11950, 0x11bf0, 0x11c50, 0x11d50,
    0x11da0, 0x11f50, 0x16130, 0x16a60, 0x16ac0, 0x16b50, 0x16d70, 0x1ccf0, 0x1d7ce, 0x1d7d8,
    0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e5f1, 0x1e950, 0x1fbf0,
];

/// The marks of Unicode 16, from the first to the last of each row: accents, vowel signs and the
/// like. The standard library does not tell them from letters or from what cannot be seen.
const MARKS: [(u32, u32); 321] = [
    (0x300, 0x36f),
    (0x483, 0x489),
    (0x591, 0x5bd),
    (0x5bf, 0x5bf),
    (0x5c1, 0x5c2),
    (0x5c4, 0x5c5),
    (0x5c7, 0x5c7),
    (0x610, 0x61a),
    (0x64b, 0x65f),
    (0x670, 0x670),
    (0x6d6, 0x6dc),
    (0x6df, 0x6e4),
    (0x6e7, 0x6e8),
    (0x6ea, 0x6ed),
    (0x711, 0x711),
    (0x730, 0x74a),
    (0x7a6, 0x7b0),
    (0x7eb, 0x7f3),
    (0x7fd, 0x7fd),
    (0x816, 0x819),
    (0x81b, 0x823),
    (0x825, 0x827),
    (0x829, 0x82d),
    (0x859, 0x85b),
    (0x897, 0x89f),
    (0x8ca, 0x8e1),
    (0x8e3, 0x903),
    (0x93a, 0x93c),
    (0x93e, 0x94f),
    (0x951, 0x957),
    (0x962, 0x963),
    (0x981, 0x983),
    (0x9bc, 0x9bc),
    (0x9be, 0x9c4),
    (0x9c7, 0x9c8),
    (0x9cb, 0x9cd),
    (0x9d7, 0x9d7),
    (0x9e2, 0x9e3),
    (0x9fe, 0x9fe),
    (0xa01, 0xa03),
    (0xa3c, 0xa3c),
    (0xa3e, 0xa42),
    (0xa47, 0xa48),
    (0xa4b, 0xa4d),
    (0xa51, 0xa51),
    (0xa70, 0xa71),
    (0xa75, 0xa75),
    (0xa81, 0xa83),
    (0xabc, 0xabc),
    (0xabe, 0xac5),
    (0xac7, 0xac9),
    (0xacb, 0xacd),
    (0xae2, 0xae3),
    (0xafa, 0xaff),
    (0xb01, 0xb03),
    (0xb3c, 0xb3c),
    (0xb3e, 0xb44),
    (0xb47, 0xb48),
    (0xb4b, 0xb4d),
    (0xb55, 0xb57),
    (0xb62, 0xb63),
    (0xb82, 0xb82),
    (0xbbe, 0xbc2),
    (0xbc6, 0xbc8),
    (0xbca, 0xbcd),
    (0xbd7, 0xbd7),
    (0xc00, 0xc04),
    (0xc3c, 0xc3c),
    (0xc3e, 0xc44),
    (0xc46, 0xc48),
    (0xc4a, 0xc4d),
    (0xc55, 0xc56),
    (0xc62, 0xc63),
    (0xc81, 0xc83),
    (0xcbc, 0xcbc),
    (0xcbe, 0xcc4),
    (0xcc6, 0xcc8),
    (0xcca, 0xccd),
    (0xcd5, 0xcd6),
    (0xce2, 0xce3),
    (0xcf3, 0xcf3),
    (0xd00, 0xd03),
    (0xd3b, 0xd3c),
    (0xd3e, 0xd44),
    (0xd46, 0xd48),
    (0xd4a, 0xd4d),
    (0xd57, 0xd57),
    (0xd62, 0xd63),
    (0xd81, 0xd83),
    (0xdca, 0xdca),
    (0xdcf, 0xdd4),
    (0xdd6, 0xdd6),
    (0xdd8, 0xddf),
    (0xdf2, 0xdf3),
    (0xe31, 0xe31),
    (0xe34, 0xe3a),
    (0xe47, 0xe4e),
    (0xeb1, 0xeb1),
    (0xeb4, 0xebc),
    (0xec8, 0xece),
    (0xf18, 0xf19),
    (0xf35, 0xf35),
    (0xf37, 0xf37),
    (0xf39, 0xf39),
    (0xf3e, 0xf3f),
    (0xf71, 0xf84),
    (0xf86, 0xf87),
    (0xf8d, 0xf97),
    (0xf99, 0xfbc),
    (0xfc6, 0xfc6),
    (0x102b, 0x103e),
    (0x1056, 0x1059),
    (0x105e, 0x1060),
    (0x1062, 0x1064),
    (0x1067, 0x106d),
    (0x1071, 0x1074),
    (0x1082, 0x108d),
    (0x108f, 0x108f),
    (0x109a, 0x109d),
    (0x135d, 0x135f),
    (0x1712, 0x1715),
    (0x1732, 0x1734),
    (0x1752, 0x1753),
    (0x1772, 0x1773),
    (0x17b4, 0x17d3),
    (0x17dd, 0x17dd),
    (0x180b, 0x180d),
    (0x180f, 0x180f),
    (0x1885, 0x1886),
    (0x18a9, 0x18a9),
    (0x1920, 0x192b),
    (0x1930, 0x193b),
    (0x1a17, 0x1a1b),
    (0x1a55, 0x1a5e),
    (0x1a60, 0x1a7c),
    (0x1a7f, 0x1a7f),
    (0x1ab0, 0x1ace),
    (0x1b00, 0x1b04),
    (0x1b34, 0x1b44),
    (0x1b6b, 0x1b73),
    (0x1b80, 0x1b82),
    (0x1ba1, 0x1bad),
    (0x1be6, 0x1bf3),
    (0x1c24, 0x1c37),
    (0x1cd0, 0x1cd2),
    (0x1cd4, 0x1ce8),
    (0x1ced, 0x1ced),
    (0x1cf4, 0x1cf4),
    (0x1cf7, 0x1cf9),
    (0x1dc0, 0x1dff),
    (0x20d0, 0x20f0),
    (0x2cef, 0x2cf1),
    (0x2d7f, 0x2d7f),
    (0x2de0, 0x2dff),
    (0x302a, 0x302f),
    (0x3099, 0x309a),
    (0xa66f, 0xa672),
    (0xa674, 0xa67d),
    (0xa69e, 0xa69f),
    (0xa6f0, 0xa6f1),
    (0xa802, 0xa802),
    (0xa806, 0xa806),
    (0xa80b, 0xa80b),
    (0xa823, 0xa827),
    (0xa82c, 0xa82c),
    (0xa880, 0xa881),
    (0xa8b4, 0xa8c5),
    (0xa8e0, 0xa8f1),
    (0xa8ff, 0xa8ff),
    (0xa926, 0xa92d),
    (0xa947, 0xa953),
    (0xa980, 0xa983),
    (0xa9b3, 0xa9c0),
    (0xa9e5, 0xa9e5),
    (0xaa29, 0xaa36),
    (0xaa43, 0xaa43),
    (0xaa4c, 0xaa4d),
    (0xaa7b, 0xaa7d),
    (0xaab0, 0xaab0),
    (0xaab2, 0xaab4),
    (0xaab7, 0xaab8),
    (0xaabe, 0xaabf),
    (0xaac1, 0xaac1),
    (0xaaeb, 0xaaef),
    (0xaaf5, 0xaaf6),
    (0xabe3, 0xabea),
    (0xabec, 0xabed),
    (0xfb1e, 0xfb1e),
    (0xfe00, 0xfe0f),
    (0xfe20, 0xfe2f),
    (0x101fd, 0x101fd),
    (0x102e0, 0x102e0),
    (0x10376, 0x1037a),
    (0x10a01, 0x10a03),
    (0x10a05, 0x10a06),
    (0x10a0c, 0x10a0f),
    (0x10a38, 0x10a3a),
    (0x10a3f, 0x10a3f),
    (0x10ae5, 0x10ae6),
    (0x10d24, 0x10d27),
    (0x10d69, 0x10d6d),
    (0x10eab, 0x10eac),
    (0x10efc, 0x10eff),
    (0x10f46, 0x10f50),
    (0x10f82, 0x10f85),
    (0x11000, 0x11002),
    (0x11038, 0x11046),
    (0x11070, 0x11070),
    (0x11073, 0x11074),
    (0x1107f, 0x11082),
    (0x110b0, 0x110ba),
    (0x110c2, 0x110c2),
    (0x11100, 0x11102),
    (0x11127, 0x11134),
    (0x11145, 0x11146),
    (0x11173, 0x11173),
    (0x11180, 0x11182),
    (0x111b3, 0x111c0),
    (0x111c9, 0x111cc),
    (0x111ce, 0x111cf),
    (0x1122c, 0x11237),
    (0x1123e, 0x1123e),
    (0x11241, 0x11241),
    (0x112df, 0x112ea),
    (0x11300, 0x11303),
    (0x1133b, 0x1133c),
    (0x1133e, 0x11344),
    (0x11347, 0x11348),
    (0x1134b, 0x1134d),
    (0x11357, 0x11357),
    (0x11362, 0x11363),
    (0x11366, 0x1136c),
    (0x11370, 0x11374),
    (0x113b8, 0x113c0),
    (0x113c2, 0x113c2),
    (0x113c5, 0x113c5),
    (0x113c7, 0x113ca),
    (0x113cc, 0x113d0),
    (0x113d2, 0x113d2),
    (0x113e1, 0x113e2),
    (0x11435, 0x11446),
    (0x1145e, 0x1145e),
    (0x114b0, 0x114c3),
    (0x115af, 0x115b5),
    (0x115b8, 0x115c0),
    (0x115dc, 0x115dd),
    (0x11630, 0x11640),
    (0x116ab, 0x116b7),
    (0x1171d, 0x1172b),
    (0x1182c, 0x1183a),
    (0x11930, 0x11935),
    (0x11937, 0x11938),
    (0x1193b, 0x1193e),
    (0x11940, 0x11940),
    (0x11942, 0x11943),
    (0x119d1, 0x119d7),
    (0x119da, 0x119e0),
    (0x119e4, 0x119e4),
    (0x11a01, 0x11a0a),
    (0x11a33, 0x11a39),
    (0x11a3b, 0x11a3e),
    (0x11a47, 0x11a47),
    (0x11a51, 0x11a5b),
    (0x11a8a, 0x11a99),
    (0x11c2f, 0x11c36),
    (0x11c38, 0x11c3f),
    (0x11c92, 0x11ca7),
    (0x11ca9, 0x11cb6),
    (0x11d31, 0x11d36),
    (0x11d3a, 0x11d3a),
    (0x11d3c, 0x11d3d),
    (0x11d3f, 0x11d45),
    (0x11d47, 0x11d47),
    (0x11d8a, 0x11d8e),
    (0x11d90, 0x11d91),
    (0x11d93, 0x11d97),
    (0x11ef3, 0x11ef6),
    (0x11f00, 0x11f01),
    (0x11f03, 0x11f03),
    (0x11f34, 0x11f3a),
    (0x11f3e, 0x11f42),
    (0x11f5a, 0x11f5a),
    (0x13440, 0x13440),
    (0x13447, 0x13455),
    (0x1611e, 0x1612f),
    (0x16af0, 0x16af4),
    (0x16b30, 0x16b36),
    (0x16f4f, 0x16f4f),
    (0x16f51, 0x16f87),
    (0x16f8f, 0x16f92),
    (0x16fe4, 0x16fe4),
    (0x16ff0, 0x16ff1),
    (0x1bc9d, 0x1bc9e),
    (0x1cf00, 0x1cf2d),
    (0x1cf30, 0x1cf46),
    (0x1d165, 0x1d169),
    (0x1d16d, 0x1d172),
    (0x1d17b, 0x1d182),
    (0x1d185, 0x1d18b),
    (0x1d1aa, 0x1d1ad),
    (0x1d242, 0x1d244),
    (0x1da00, 0x1da36),
    (0x1da3b, 0x1da6c),
    (0x1da75, 0x1da75),
    (0x1da84, 0x1da84),
    (0x1da9b, 0x1da9f),
    (0x1daa1, 0x1daaf),
    (0x1e000, 0x1e006),
    (0x1e008, 0x1e018),
    (0x1e01b, 0x1e021),
    (0x1e023, 0x1e024),
    (0x1e026, 0x1e02a),
    (0x1e08f, 0x1e08f),
    (0x1e130, 0x1e136),
    (0x1e2ae, 0x1e2ae),
    (0x1e2ec, 0x1e2ef),
    (0x1e4ec, 0x1e4ef),
    (0x1e5ee, 0x1e5ef),
    (0x1e8d0, 0x1e8d6),
    (0x1e944, 0x1e94a),
    (0xe0100, 0xe01ef),
];

/// Letters that are numbers.
const NUMBERS: &str = "㐅㒃㠪㭍一七万三两九二五亖京亿什仟仨伍佰俩倆億兆兩八六十千卄卅卌叁参參叄四壱壹幺廾廿弌弍弎弐拐拾捌柒洞漆玖百皕秭肆萬貮貳贰鈎钩阡陆陌陸零參拾兩零六陸什𠀁𠁤𠃢𠄡𠤪𠦃𠦌𠦜𠫪𠫽𠬙𢎐𢦘𣬛𦉭廾";

/// The value of a decimal digit of any script.
pub fn digit(c: char) -> Option<u32> {
    let code = c as u32;
    if code < 0x660 {
        return c.to_digit(10);
    }
    let zero = ZEROS.iter().rev().find(|zero| **zero <= code)?;
    Some(code - zero).filter(|n| *n < 10)
}

/// A digit that is not for counting on: `²`, `①`.
fn small_digit(c: char) -> bool {
    matches!(c as u32, 0xb2..=0xb3 | 0xb9 | 0x1369..=0x1371 | 0x19da | 0x2070 | 0x2074..=0x2079 | 0x2080..=0x2089 | 0x2460..=0x2468 | 0x2474..=0x247c | 0x2488..=0x2490 | 0x24ea | 0x24f5..=0x24fd | 0x24ff | 0x2776..=0x277e | 0x2780..=0x2788 | 0x278a..=0x2792 | 0x10a40..=0x10a43 | 0x10e60..=0x10e68 | 0x11052..=0x1105a | 0x1f100..=0x1f10a)
}

pub fn is_digit(c: char) -> bool {
    digit(c).is_some() || small_digit(c)
}

pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// What the standard library writes with a number: what cannot be seen, and marks.
fn is_escaped(c: char) -> bool {
    c.escape_debug().count() > 1
}

/// Whether a sign belongs to the letter before it, as an accent.
fn is_mark(c: char) -> bool {
    let code = c as u32;
    let row = MARKS.partition_point(|(_, last)| *last < code);
    MARKS.get(row).is_some_and(|(first, _)| *first <= code)
}

/// The letters of Korean that are only there to be nothing.
fn is_filler(c: char) -> bool {
    matches!(c as u32, 0x115f | 0x1160 | 0x3164 | 0xffa0)
}

/// Whether `repr` shows the letter as it is.
pub fn is_printable(c: char) -> bool {
    match c.is_ascii() {
        true => (' '..='~').contains(&c),
        false => !is_escaped(c) || is_mark(c) || is_filler(c),
    }
}

/// `Ⅷ` and its like: letters of a name, but not of a word.
fn is_letter_number(c: char) -> bool {
    c.is_alphabetic() && c.is_numeric()
}

/// Whether `isalpha` holds: vowel signs, numbers and letters in circles are no letters.
pub fn is_letter(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphabetic();
    }
    let circled = matches!(c as u32,
        0x24b6..=0x24e9 | 0x1f130..=0x1f149 | 0x1f150..=0x1f169 | 0x1f170..=0x1f189);
    c.is_alphabetic() && !c.is_numeric() && !circled && !is_mark(c)
}

pub fn is_number(c: char) -> bool {
    c.is_numeric() || is_digit(c) || !c.is_ascii() && NUMBERS.contains(c)
}

/// Whether a name may have the letter, and whether as its first one.
pub fn is_in_name(c: char, first: bool) -> bool {
    let later = |c| {
        let sign = matches!(c as u32, 0xb7 | 0x387 | 0x1369..=0x1371 | 0x19da | 0x200c..=0x200d | 0x203f..=0x2040 | 0x2054 | 0x2118 | 0x212e | 0x30fb | 0xfe33..=0xfe34 | 0xfe4d..=0xfe4f | 0xff3f | 0xff65);
        sign || is_mark(c) || digit(c).is_some()
    };
    c == '_' || is_letter(c) || is_letter_number(c) || !first && later(c)
}

/// The text with all letters outside of ASCII written with a backslash.
pub fn ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c as u32 {
            0..=0x7f => out.push(c),
            n => {
                let (sign, digits) = match n {
                    ..=0xff => ('x', 2),
                    0x100..=0xffff => ('u', 4),
                    _ => ('U', 8),
                };
                out.extend(['\\', sign]);
                let digit = |at: u32| char::from_digit(n >> (4 * at) & 15, 16);
                out.extend((0..digits).rev().filter_map(digit));
            }
        }
    }
    out
}

/// Whether it is a large letter that is only for the front of a word, as `ǅ`.
pub fn is_title_letter(c: char) -> bool {
    matches!(
        c,
        'ǅ' | 'ǈ' | 'ǋ' | 'ǲ' | '\u{1f88}'..='\u{1f8f}' | '\u{1f98}'..='\u{1f9f}'
            | '\u{1fa8}'..='\u{1faf}' | '\u{1fbc}' | '\u{1fcc}' | '\u{1ffc}'
    )
}

/// The letter as the first one of a title.
fn title_letter(c: char, out: &mut String) {
    let after = |by: u32| char::from_u32(c as u32 + by);
    let special = match c {
        _ if is_title_letter(c) => Some(c),
        'Ǆ' | 'ǆ' => Some('ǅ'),
        'Ǉ' | 'ǉ' => Some('ǈ'),
        'Ǌ' | 'ǌ' => Some('ǋ'),
        'Ǳ' | 'ǳ' => Some('ǲ'),
        // Greek letters with a small iota, which stays small.
        '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}' => after(8),
        '\u{1fb3}' | '\u{1fc3}' | '\u{1ff3}' => after(9),
        // Georgian has large letters for whole words only.
        '\u{10d0}'..='\u{10ff}' => Some(c),
        _ => None,
    };
    if let Some(c) = special {
        out.push(c);
        return;
    }
    let mut upper = c.to_uppercase();
    out.extend(upper.next());
    for rest in upper {
        match (c, rest) {
            ('ŉ', _) => out.push(rest),
            ('\u{1fb2}'..='\u{1ff7}', 'Ι') => out.push('\u{345}'),
            // `ß` is `Ss` in front of a word.
            _ => out.extend(rest.to_lowercase()),
        }
    }
}

/// The letter for a comparison that does not care for large and small ones.
pub fn fold_letter(c: char, out: &mut String) {
    match c {
        'a'..='z' | 'ı' => out.push(c),
        'ẞ' => out.push_str("ss"),
        // The large letters of Cherokee are the older ones.
        '\u{13a0}'..='\u{13fd}' | '\u{ab70}'..='\u{abbf}' => out.extend(c.to_uppercase()),
        _ => out.extend(c.to_uppercase().flat_map(char::to_lowercase)),
    }
}

fn cased(c: char) -> bool {
    c.is_lowercase() || c.is_uppercase() || is_title_letter(c)
}

/// The small letters of a text: `Σ` has another one at the end of a word. Where a word ends, past
/// apostrophes and accents, only the function for whole texts knows.
pub struct Small(std::vec::IntoIter<char>);

impl Small {
    pub fn of(text: &str) -> Self {
        let mut forms = Vec::new();
        if text.contains('Σ') {
            let whole = text.to_lowercase();
            let mut small = whole.chars();
            for c in text.chars() {
                let form = small.nth(c.to_lowercase().count() - 1);
                if c == 'Σ' {
                    forms.extend(form);
                }
            }
        }
        Self(forms.into_iter())
    }

    /// Every letter of the text goes through here, in its order; `small` says how it comes out.
    pub fn letter(&mut self, c: char, small: bool, out: &mut String) {
        let form = if c == 'Σ' { self.0.next() } else { None };
        match (small, form) {
            (true, Some(form)) => out.push(form),
            (true, None) => out.extend(c.to_lowercase()),
            (false, _) => title_letter(c, out),
        }
    }
}

pub fn title(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    let mut small = Small::of(text);
    for c in text.chars() {
        small.letter(c, inside, &mut out);
        inside = cased(c);
    }
    out
}

pub fn is_title(text: &str) -> bool {
    let (mut inside, mut any) = (false, false);
    for c in text.chars() {
        let upper = c.is_uppercase() || is_title_letter(c);
        if upper && inside || c.is_lowercase() && !inside {
            return false;
        }
        inside = cased(c);
        any |= inside;
    }
    any
}

/// Whether there is a letter with two cases, and none that `other` holds of.
pub fn all_cased(text: &str, other: impl Fn(char) -> bool) -> bool {
    text.chars().any(cased) && !text.chars().any(other)
}

/// Lines of a text, with their ends if `keep`.
pub fn lines(text: &str, keep: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let breaks = matches!(
            c,
            '\n' | '\r' | '\x0b' | '\x0c' | '\x1c'..='\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}'
        );
        if !breaks {
            continue;
        }
        if c == '\r' && chars.peek().is_some_and(|(_, c)| *c == '\n') {
            chars.next();
        }
        let next = chars.peek().map_or(text.len(), |(at, _)| *at);
        out.push(text[start..if keep { next } else { at }].to_string());
        start = next;
    }
    if start < text.len() {
        out.push(text[start..].to_string());
    }
    out
}

/// The codecs that plugins have.
#[derive(Clone, Copy, PartialEq)]
enum Codec {
    Utf8,
    Ascii,
    Latin1,
}

/// Where `str.format` takes its values from.
struct Fields<'a> {
    pos: &'a [PyVal],
    named: &'a [(crate::value::Name, PyVal)],
    /// Of `str.format_map`.
    map: Option<&'a PyVal>,
    /// The number of the next `{}`; `None` once a field had a number.
    next: Option<usize>,
    /// A field had none.
    counted: bool,
}

impl PyVm {
    fn codec(&self, name: &str) -> Res<Codec> {
        let plain = name.to_ascii_lowercase().replace(['_', ' '], "-");
        Ok(match plain.as_str() {
            "utf-8" | "utf8" | "u8" | "utf" | "cp65001" => Codec::Utf8,
            "ascii" | "us-ascii" | "646" => Codec::Ascii,
            "latin-1" | "latin1" | "iso-8859-1" | "iso8859-1" | "l1" | "8859" | "cp819"
            | "latin" => Codec::Latin1,
            _ => {
                let known = [
                    "utf", "cp", "windows", "koi", "iso", "mac", "gb", "big5", "euc", "shift",
                ];
                let more = match known.iter().any(|k| plain.starts_with(k)) {
                    true => " (plugins have utf-8, ascii and latin-1)",
                    false => "",
                };
                return Err(
                    self.runtime_err("LookupError", format!("unknown encoding: {name}{more}"))
                );
            }
        })
    }

    pub(crate) fn encode(&mut self, text: &str, name: &str, errors: &str) -> Res {
        let codec = self.codec(name)?;
        self.made(text.len())?;
        if codec == Codec::Utf8 || text.is_ascii() {
            return self.new_obj(HeapObj::Bytes(text.as_bytes().into()));
        }
        let (most, name) = match codec {
            Codec::Latin1 => (256, "latin-1"),
            _ => (128, "ascii"),
        };
        let mut out = Vec::with_capacity(text.len());
        let chars: Vec<char> = text.chars().collect();
        for (at, c) in chars.iter().enumerate() {
            let code = *c as u32;
            if code < most {
                out.push(code as u8);
                continue;
            }
            match errors {
                "strict" => {
                    let bad = chars[at..]
                        .iter()
                        .take_while(|c| **c as u32 >= most)
                        .count();
                    let what = match bad {
                        1 => format!("character '{}' in position {at}", ascii(&c.to_string())),
                        n => format!("characters in position {at}-{}", at + n - 1),
                    };
                    let why =
                        format!("'{name}' codec can't encode {what}: ordinal not in range({most})");
                    return Err(self.runtime_err("UnicodeEncodeError", why));
                }
                "ignore" => {}
                "replace" => out.push(b'?'),
                "backslashreplace" => out.extend(ascii(&c.to_string()).bytes()),
                "xmlcharrefreplace" => out.extend(format!("&#{code};").bytes()),
                other => return Err(self.no_handler(other)),
            }
        }
        self.new_obj(HeapObj::Bytes(out.into()))
    }

    fn no_handler(&self, name: &str) -> PyError {
        self.runtime_err(
            "LookupError",
            format!("unknown error handler name '{name}'"),
        )
    }

    pub(crate) fn decode(&mut self, bytes: &[u8], name: &str, errors: &str) -> Res {
        let codec = self.codec(name)?;
        self.made(bytes.len())?;
        if codec == Codec::Latin1 {
            return self.new_text(bytes.iter().map(|b| char::from(*b)).collect());
        }
        let mut out = String::with_capacity(bytes.len());
        let mut at = 0;
        while at < bytes.len() {
            let (good, bad, why) = match codec {
                Codec::Utf8 => match std::str::from_utf8(&bytes[at..]) {
                    Ok(_) => (bytes.len() - at, 0, ""),
                    Err(error) => {
                        let good = error.valid_up_to();
                        let first = bytes[at + good];
                        let why = match error.error_len() {
                            None => "unexpected end of data",
                            Some(_) if matches!(first, 0x80..=0xc1 | 0xf5..=0xff) => {
                                "invalid start byte"
                            }
                            Some(_) => "invalid continuation byte",
                        };
                        (
                            good,
                            error.error_len().unwrap_or(bytes.len() - at - good),
                            why,
                        )
                    }
                },
                _ => {
                    let good = bytes[at..].iter().take_while(|b| b.is_ascii()).count();
                    let bad = usize::from(at + good < bytes.len());
                    (good, bad, "ordinal not in range(128)")
                }
            };
            out.push_str(std::str::from_utf8(&bytes[at..at + good]).unwrap_or(""));
            at += good;
            if bad == 0 {
                continue;
            }
            match errors {
                "strict" => {
                    let name = if codec == Codec::Utf8 {
                        "utf-8"
                    } else {
                        "ascii"
                    };
                    let what = match bad {
                        1 => format!("byte 0x{:02x} in position {at}", bytes[at]),
                        n => format!("bytes in position {at}-{}", at + n - 1),
                    };
                    let why = format!("'{name}' codec can't decode {what}: {why}");
                    return Err(self.runtime_err("UnicodeDecodeError", why));
                }
                "ignore" => {}
                "replace" => out.push('\u{fffd}'),
                "backslashreplace" => {
                    for byte in &bytes[at..at + bad] {
                        out.push_str(&format!("\\x{byte:02x}"));
                    }
                }
                other => return Err(self.no_handler(other)),
            }
            at += bad;
        }
        self.new_text(out)
    }

    // Formatting

    /// `format(value, spec)`, with `!r` and the like done first.
    pub(crate) fn formatted(
        &mut self,
        value: PyVal,
        conversion: Option<char>,
        spec: &str,
        mut host: Host,
    ) -> Res<String> {
        let value = match conversion {
            None => value,
            Some('s') => PyVal::Str(self.text_of(&value, false, host.as_deref_mut())?),
            Some('r') => PyVal::Str(self.text_of(&value, true, host.as_deref_mut())?),
            Some('a') => PyVal::Str(ascii(&self.text_of(&value, true, host.as_deref_mut())?)),
            Some(other) => {
                return Err(self.value_err(format!("Unknown conversion specifier {other}")));
            }
        };
        if matches!(
            self.heap.of(&value),
            Some(HeapObj::Instance(_) | HeapObj::Class(_))
        ) {
            let args = vec![PyVal::text(spec)];
            if let Some(text) =
                self.call_special(&value, "__format__", args, host.as_deref_mut())?
            {
                return match self.plain(text) {
                    PyVal::Str(text) => Ok(text),
                    other => {
                        let of = self.type_name(&other);
                        Err(self.type_err(format!("__format__ must return a str, not {of}")))
                    }
                };
            }
        }
        self.format_plain(&value, spec, host)
    }

    /// The same without asking a `__format__`.
    pub(crate) fn format_plain(&mut self, value: &PyVal, spec: &str, host: Host) -> Res<String> {
        if spec.is_empty() {
            return self.text_of(value, false, host);
        }
        let inner = self.plain(value.clone());
        let done = match (&inner, self.num(&inner)) {
            (PyVal::Str(text), _) => {
                self.consume_fuel(text.len() as u64 / 4096)?;
                format::format_str(text, spec)
            }
            (_, Some(Num::Float(x))) => format::format_float(x, spec),
            (_, Some(n)) => {
                let of = if matches!(inner, PyVal::Bool(_)) {
                    "bool"
                } else {
                    "int"
                };
                let n = n.big().unwrap_or_default();
                self.consume_fuel(n.parts() as u64 * n.parts() as u64 / 256)?;
                format::format_int(&n, spec, of)
            }
            _ => {
                let of = self.type_name(value);
                let why = format!("unsupported format string passed to {of}.__format__");
                return Err(self.type_err(why));
            }
        };
        done.map_err(|why| match why.as_str() {
            "int too large to convert to float" | "Python int too large to convert to C long" => {
                self.runtime_err("OverflowError", why)
            }
            _ if why.starts_with("%c arg") => self.runtime_err("OverflowError", why),
            format::TOO_LONG => self.runtime_err("MemoryError", why),
            _ => self.value_err(why),
        })
    }

    /// `text.format(*args, **named)`.
    pub(crate) fn str_format(
        &mut self,
        text: &str,
        args: &Args,
        map: Option<&PyVal>,
        host: Host,
    ) -> Res {
        let mut fields = Fields {
            pos: &args.pos,
            named: &args.named,
            map,
            next: Some(0),
            counted: false,
        };
        let out = self.fill(text, &mut fields, 2, host)?;
        self.new_text(out)
    }

    fn fill(
        &mut self,
        text: &str,
        fields: &mut Fields<'_>,
        deep: usize,
        mut host: Host,
    ) -> Res<String> {
        if deep == 0 {
            return Err(self.value_err("Max string recursion exceeded"));
        }
        self.consume_fuel(text.len() as u64 / 64)?;
        let mut out = String::new();
        for piece in format::pieces(text).map_err(|why| self.value_err(why))? {
            let (name, conversion, spec) = match piece {
                Piece::Text(text) => {
                    out.push_str(&text);
                    continue;
                }
                Piece::Field {
                    name,
                    conversion,
                    spec,
                } => (name, conversion, spec),
            };
            self.consume_fuel(1)?;
            let value = self.field(&name, fields, host.as_deref_mut())?;
            let spec = match spec.contains(['{', '}']) {
                true => self.fill(&spec, fields, deep - 1, host.as_deref_mut())?,
                false => spec,
            };
            out.push_str(&self.formatted(value, conversion, &spec, host.as_deref_mut())?);
            if out.len() > MAX_STR_LEN {
                return Err(self.too_long(out.len()));
            }
        }
        Ok(out)
    }

    fn field(&mut self, name: &str, fields: &mut Fields<'_>, mut host: Host) -> Res {
        let (first, steps) = format::steps(name).map_err(|why| self.value_err(why))?;
        let by_number = !first.is_empty() && first.bytes().all(|b| b.is_ascii_digit());
        let place = if first.is_empty() {
            let Some(next) = fields.next else {
                let why = "cannot switch from manual field specification to automatic field \
                           numbering";
                return Err(self.value_err(why));
            };
            fields.counted = true;
            fields.next = Some(next + 1);
            Some(next)
        } else if by_number {
            if fields.counted {
                let why = "cannot switch from automatic field numbering to manual field \
                           specification";
                return Err(self.value_err(why));
            }
            fields.next = None;
            let place = first.parse::<usize>();
            Some(place.map_err(|_| self.value_err("Too many decimal digits in format string"))?)
        } else {
            None
        };
        let mut value = match (place, fields.map) {
            (Some(_), Some(_)) => {
                return Err(self.value_err("Format string contains positional fields"));
            }
            (Some(at), None) => match fields.pos.get(at) {
                Some(value) => value.clone(),
                None => {
                    let why =
                        format!("Replacement index {at} out of range for positional args tuple");
                    return Err(self.runtime_err("IndexError", why));
                }
            },
            (None, Some(map)) => self.get_item(map, &PyVal::Str(first), host.as_deref_mut())?,
            (None, None) => match fields.named.iter().find(|(n, _)| **n == *first) {
                Some((_, value)) => value.clone(),
                None => return Err(self.err_with("KeyError", vec![PyVal::Str(first)])),
            },
        };
        for step in steps {
            value = match step {
                Step::Attr(name) => self.get_attr(&value, &name, host.as_deref_mut())?,
                Step::Item(name) => {
                    let idx = match name.parse::<i64>() {
                        Ok(n) if name.bytes().all(|b| b.is_ascii_digit()) => PyVal::Int(n),
                        _ => PyVal::Str(name),
                    };
                    self.get_item(&value, &idx, host.as_deref_mut())?
                }
            };
        }
        Ok(value)
    }

    /// `text % values`.
    pub(crate) fn percent(&mut self, text: &str, values: &PyVal, mut host: Host) -> Res<String> {
        self.consume_fuel(text.len() as u64 / 64)?;
        let pieces = format::percent_pieces(text).map_err(|why| self.value_err(why))?;
        let object = matches!(self.heap.of(values), Some(HeapObj::Instance(_)));
        let mapping = match self.kind_of(values) {
            Kind::Dict | Kind::List | Kind::Range | Kind::Bytes => true,
            Kind::Object => object && self.special(values, "__getitem__").is_some(),
            _ => false,
        };
        let row: Vec<PyVal> = match values {
            PyVal::Tuple(items) => items.to_vec(),
            other => vec![other.clone()],
        };
        let mut row = row.into_iter();
        let mut out = String::new();
        let mut by_name = false;
        for piece in pieces {
            let one = match piece {
                PercentPiece::Text(text) => {
                    out.push_str(&text);
                    continue;
                }
                PercentPiece::Value(one) => one,
            };
            self.consume_fuel(1)?;
            let few = "not enough arguments for format string";
            let mut star = |vm: &Self, amount: Option<Amount>| match amount {
                None => Ok(None),
                Some(Amount::Is(n)) => Ok(Some(n as i64)),
                Some(Amount::Star) => match row.next() {
                    Some(value) => match value.as_int() {
                        Some(n) if n.unsigned_abs() as usize <= MAX_STR_LEN => Ok(Some(n)),
                        Some(_) => Err(vm.runtime_err("OverflowError", "width too big")),
                        None => Err(vm.type_err("* wants int")),
                    },
                    None => Err(vm.type_err(few)),
                },
            };
            let width = star(self, one.width)?.unwrap_or(0);
            let precision = star(self, one.precision)?.map(|n| n.max(0) as usize);
            let value = match &one.key {
                Some(key) => {
                    if !mapping {
                        return Err(self.type_err("format requires a mapping"));
                    }
                    by_name = true;
                    self.get_item(values, &PyVal::text(key), host.as_deref_mut())?
                }
                None => row.next().ok_or_else(|| self.type_err(few))?,
            };
            let value = self.number_for(one.kind, value, host.as_deref_mut())?;
            let mut one = one;
            one.left |= width < 0;
            let width = width.unsigned_abs() as usize;
            let digits = precision
                .filter(|_| !matches!(one.kind, 's' | 'r' | 'a' | 'c'))
                .unwrap_or(0);
            if width.max(digits) > MAX_STR_LEN {
                return Err(self.too_long(width.max(digits)));
            }
            out.push_str(&self.percent_one(
                &mut one,
                width,
                precision,
                value,
                host.as_deref_mut(),
            )?);
            if out.len() > MAX_STR_LEN {
                return Err(self.too_long(out.len()));
            }
        }
        if row.next().is_some() && !by_name && !mapping {
            return Err(self.type_err("not all arguments converted during string formatting"));
        }
        Ok(out)
    }

    /// An object as the number that `%d` or `%f` wants, if it can be one.
    fn number_for(&mut self, kind: char, value: PyVal, mut host: Host) -> Res {
        let ways: &[&str] = match kind {
            'd' | 'i' | 'u' => &["__int__", "__index__"],
            'x' | 'X' | 'o' | 'c' => &["__index__"],
            'e' | 'E' | 'f' | 'F' | 'g' | 'G' => &["__float__", "__index__"],
            _ => return Ok(value),
        };
        if self.num(&value).is_none() {
            for way in ways {
                let args = Vec::new();
                if let Some(number) = self.call_special(&value, way, args, host.as_deref_mut())? {
                    return Ok(number);
                }
            }
        }
        Ok(value)
    }

    fn percent_one(
        &mut self,
        one: &mut Percent,
        width: usize,
        precision: Option<usize>,
        value: PyVal,
        host: Host,
    ) -> Res<String> {
        let kind = one.kind;
        let of = self.type_name(&value);
        let number = self.num(&value);
        let (neg, prefix, body) = match kind {
            's' | 'r' | 'a' => {
                let mut text = self.text_of(&value, kind != 's', host)?;
                if kind == 'a' {
                    text = ascii(&text);
                }
                if let Some(most) = precision {
                    text = text.chars().take(most).collect();
                }
                one.zero = false;
                return Ok(format::percent_pad(one, width, "", &text));
            }
            'c' => {
                let letter = match (&value, number) {
                    (PyVal::Str(text), _) if text.chars().count() == 1 => text.clone(),
                    (PyVal::Str(text), _) => {
                        let len = text.chars().count();
                        let why = format!(
                            "%c requires an int or a unicode character, not a string of length {len}"
                        );
                        return Err(self.type_err(why));
                    }
                    (_, Some(Num::Int(n))) => {
                        let letter = u32::try_from(n).ok().and_then(char::from_u32);
                        let why = "%c arg not in range(0x110000)";
                        letter
                            .ok_or_else(|| self.runtime_err("OverflowError", why))?
                            .to_string()
                    }
                    (_, Some(Num::Big(_))) => {
                        let why = "%c arg not in range(0x110000)";
                        return Err(self.runtime_err("OverflowError", why));
                    }
                    _ => {
                        let why = format!("%c requires an int or a unicode character, not {of}");
                        return Err(self.type_err(why));
                    }
                };
                one.zero = false;
                return Ok(format::percent_pad(one, width, "", &letter));
            }
            'd' | 'i' | 'u' | 'x' | 'X' | 'o' => {
                let whole = match number {
                    Some(Num::Float(x)) if matches!(kind, 'd' | 'i' | 'u') => {
                        let n = self.whole_of(x)?;
                        self.num(&n).as_ref().and_then(Num::big)
                    }
                    Some(Num::Float(_)) | None => None,
                    Some(n) => n.big(),
                };
                let Some(n) = whole else {
                    let what = match kind {
                        'd' | 'i' | 'u' => "a real number is required",
                        _ => "an integer is required",
                    };
                    return Err(self.type_err(format!("%{kind} format: {what}, not {of}")));
                };
                let (radix, prefix) = match kind {
                    'x' => (16, "0x"),
                    'X' => (16, "0X"),
                    'o' => (8, "0o"),
                    _ => (10, ""),
                };
                let mut digits = self.digits(&n, radix)?;
                if let Some(least) = precision {
                    digits = "0".repeat(least.saturating_sub(digits.len())) + &digits;
                }
                if kind == 'X' {
                    digits.make_ascii_uppercase();
                }
                (n.is_negative(), if one.alt { prefix } else { "" }, digits)
            }
            'e' | 'E' | 'f' | 'F' | 'g' | 'G' => {
                let Some(n) = number else {
                    return Err(self.type_err(format!("must be real number, not {of}")));
                };
                let x = self.float_of(&n)?;
                if precision.is_some_and(|digits| digits > format::MOST_DIGITS) {
                    return Err(self.runtime_err("MemoryError", format::TOO_LONG));
                }
                let neg = x.is_sign_negative() && !x.is_nan();
                (neg, "", format::percent_float(x, one, precision))
            }
            other => {
                let shown = if (' '..='~').contains(&other) {
                    other
                } else {
                    '?'
                };
                let why = format!(
                    "unsupported format character '{shown}' ({:#x}) at index {}",
                    other as u32, one.at
                );
                return Err(self.value_err(why));
            }
        };
        let sign = match (neg, one.sign) {
            (true, _) => "-",
            (_, Some('+')) => "+",
            (_, Some(_)) => " ",
            _ => "",
        };
        Ok(format::percent_pad(
            one,
            width,
            &format!("{sign}{prefix}"),
            &body,
        ))
    }

    /// The digits of a whole number, of which a person can ask for so many.
    pub(crate) fn digits(&mut self, n: &BigInt, radix: u32) -> Res<String> {
        const MOST: u64 = 4300;
        if n.bits() > 64 {
            self.consume_fuel(n.parts() as u64 * n.parts() as u64 / 256)?;
        }
        let digits = n.digits(radix);
        if radix == 10 && digits.len() as u64 > MOST {
            return Err(self.too_many_digits());
        }
        Ok(digits)
    }

    pub(crate) fn too_many_digits(&self) -> PyError {
        self.value_err(
            "Exceeds the limit (4300 digits) for integer string conversion; use \
             sys.set_int_max_str_digits() to increase the limit",
        )
    }
}
