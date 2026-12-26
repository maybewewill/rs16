//! GoldSrc `sound/sentences.txt` & VOX speech concatenation parser.

use std::collections::HashMap;

/// Sentences the engine keeps (`CVOXFILESENTENCEMAX`).
const MAX_SENTENCES: usize = 2048;
/// Words of one sentence, parameter blocks included (`CVOXWORDMAX`).
const MAX_WORDS: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub struct VoxWord {
    /// VFS-normalized relative sound path (without `sound/` prefix, e.g. `"hgrunt/take.wav"`).
    pub path: String,
    pub volume: f32,
    pub pitch: u8,
    /// Whether the sentence sets the pitch. An unset one plays like 100, but the start cut of
    /// the word then holds for a pitch-shifted sentence too.
    pub pitch_set: bool,
    pub start_pct: u8,
    pub end_pct: u8,
    pub time_compress: u8,
    /// Always 0: a pause is the word `_comma` or `_period`, a sound file of its own.
    pub pause_sec: f32,
}

#[derive(Debug, Clone, Default)]
pub struct SentenceTable {
    entries: Vec<(String, String)>,
    by_name: HashMap<String, usize>,
}

impl SentenceTable {
    pub fn parse(text: &str) -> Self {
        let mut table = Self::default();
        table.parse_append(text);
        table
    }

    /// Reads one file as `0x10202a90` does: a name, then the rest of the line. Only a line that
    /// starts with `/` is a comment. A name that comes twice has two numbers; asked by its name
    /// it is the first.
    pub fn parse_append(&mut self, text: &str) {
        for line in text.split(['\n', '\r']) {
            let line = line.trim_start_matches([' ', '\t']);
            if line.is_empty() || line.starts_with('/') || self.entries.len() >= MAX_SENTENCES {
                continue;
            }
            let (name, body) = line.split_once([' ', '\t']).unwrap_or((line, ""));
            let name = name.to_ascii_uppercase();
            let body = body.trim_start_matches([' ', '\t']).to_string();
            let number = self.entries.len();
            self.entries.push((name.clone(), body));
            self.by_name.entry(name).or_insert(number);
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get_body(&self, name_or_ref: &str) -> Option<&str> {
        let trimmed = name_or_ref.trim().trim_start_matches('%');
        if let Some(rest) = trimmed.strip_prefix('!') {
            if let Ok(idx) = rest.parse::<usize>() {
                return self.entries.get(idx).map(|(_, b)| b.as_str());
            }
            let key = rest.to_ascii_uppercase();
            return self
                .by_name
                .get(&key)
                .map(|&idx| self.entries[idx].1.as_str());
        }
        let key = trimmed.trim_start_matches('#').to_ascii_uppercase();
        self.by_name
            .get(&key)
            .map(|&idx| self.entries[idx].1.as_str())
    }

    /// Resolve `!SENTENCE`, `!42`, `%!MRAD_*`, or raw VOX words (such as `spk "vox/hello world"`).
    pub fn resolve(&self, spec: &str) -> Option<Vec<VoxWord>> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return None;
        }
        let body = if trimmed.starts_with(['!', '#', '%']) {
            self.get_body(trimmed)?
        } else if let Some(found) = self.get_body(trimmed) {
            found
        } else {
            trimmed
        };
        let words = parse_vox_body(body);
        (!words.is_empty()).then_some(words)
    }
}

/// Volume, pitch, start, end and time compression of a word (`voxword_t`).
#[derive(Clone, Copy)]
struct Params {
    volume: i32,
    pitch: i32,
    start: i32,
    end: i32,
    time_compress: i32,
}

const DEFAULTS: Params = Params {
    volume: 100,
    pitch: -1,
    start: 0,
    end: 100,
    time_compress: 0,
};

/// Splits a sentence into words (`VOX_ParseString`, inlined in `0x102023a0`). A comma or full
/// stop that is not the last character is a word of its own.
fn split_words(body: &[u8]) -> Vec<Vec<u8>> {
    let at = |i: usize| body.get(i).copied().unwrap_or(0);
    let is_gap = |c: u8| matches!(c, b' ' | b'.' | b',');
    let mut words = Vec::new();
    let (mut from, mut i) = (0, 0);
    loop {
        while at(i) != 0 && !is_gap(at(i)) && at(i) != b'(' {
            i += 1;
        }
        if at(i) == b'(' {
            while at(i) != 0 && at(i) != b')' {
                i += 1;
            }
            i += usize::from(at(i) != 0);
        }
        // The character here ends the word whatever it is.
        words.push(body[from..i.min(body.len())].to_vec());
        let end = at(i);
        if end == 0 || words.len() >= MAX_WORDS {
            break;
        }
        if matches!(end, b'.' | b',') && !matches!(at(i + 1), 0 | b'\n' | b'\r') {
            words.push(if end == b'.' {
                b"_period".to_vec()
            } else {
                b"_comma".to_vec()
            });
            if words.len() >= MAX_WORDS {
                break;
            }
        }
        i += 1;
        while is_gap(at(i)) {
            i += 1;
        }
        if at(i) == 0 {
            break;
        }
        from = i;
    }
    words
}

/// Takes the `(v80 p120 s10 e90 t30)` off a word (`VOX_ParseWordParams`, `0x10202850`). Alone it
/// sets the defaults of the words after it, and `None` comes back.
fn parse_params(word: &mut Vec<u8>, sticky: &mut Params) -> Option<Params> {
    let mut p = *sticky;
    if word.last() != Some(&b')') {
        return Some(p);
    }
    let open = word.iter().position(|&c| c == b'(' || c == b')')?;
    if word[open] == b')' {
        return None;
    }
    let block = word.split_off(open);
    let mut i = 1;
    while let Some(&key) = block.get(i) {
        if key == b')' {
            break;
        }
        i += 1;
        if !matches!(key, b'v' | b'p' | b's' | b'e' | b't') {
            continue;
        }
        let digits = block[i..]
            .iter()
            .take(7)
            .take_while(|c| c.is_ascii_digit())
            .count();
        if digits == 0 {
            break;
        }
        let value = block[i..i + digits]
            .iter()
            .fold(0, |v, c| v * 10 + i32::from(c - b'0'));
        i += digits;
        match key {
            b'v' => p.volume = value,
            b'p' => p.pitch = value,
            b's' => p.start = value,
            b'e' => p.end = value,
            _ => p.time_compress = value,
        }
    }
    if word.is_empty() {
        *sticky = p;
        return None;
    }
    Some(p)
}

/// The words of a sentence body, `VOX_LoadSound` (`0x102023a0`). Everything up to the last `/`
/// is the directory of all words. A body retail refuses gives no words.
pub fn parse_vox_body(body: &str) -> Vec<VoxWord> {
    let (dir, rest) = match body.rfind('/') {
        Some(slash) => body.split_at(slash + 1),
        None => ("vox/", body),
    };
    if dir.len() >= 32 || rest.len() > 511 {
        return Vec::new();
    }
    let mut sticky = DEFAULTS;
    split_words(rest.as_bytes())
        .into_iter()
        .filter_map(|mut word| {
            let p = parse_params(&mut word, &mut sticky)?;
            let mut path = format!("{dir}{}.wav", String::from_utf8_lossy(&word));
            path.make_ascii_lowercase();
            let byte = |v: i32| v.min(255) as u8;
            Some(VoxWord {
                path,
                volume: p.volume as f32 / 100.0,
                pitch: if p.pitch < 0 { 100 } else { byte(p.pitch) },
                pitch_set: p.pitch >= 0,
                start_pct: byte(p.start),
                end_pct: byte(p.end),
                time_compress: byte(p.time_compress),
                pause_sec: 0.0,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doubled_name_keeps_both_numbers_and_means_the_first() {
        let table = SentenceTable::parse("A one\nB two\nA three\nC four\n");
        assert_eq!(table.len(), 4);
        assert_eq!(table.get_body("!A"), Some("one"));
        assert_eq!(table.get_body("!3"), Some("four"));
    }

    #[test]
    fn parses_sentences_txt_vox_syntax_and_indices() {
        let src = r#"
// comment
HG_GREN1 hgrunt/(t30) clik take!(e75) cover!(s5), clik(p120)
RADIO_GO radio/go.
"#;
        let table = SentenceTable::parse(src);
        assert_eq!(table.len(), 2);

        let w = table.resolve("!HG_GREN1").expect("resolve by name");
        let paths: Vec<&str> = w.iter().map(|w| w.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "hgrunt/clik.wav",
                "hgrunt/take!.wav",
                "hgrunt/cover!.wav",
                "hgrunt/_comma.wav",
                "hgrunt/clik.wav"
            ]
        );
        assert_eq!(
            (w[0].time_compress, w[1].end_pct, w[2].start_pct),
            (30, 75, 5)
        );
        assert_eq!((w[4].pitch, w[4].time_compress), (120, 30));

        // The full stop that ends the line is no word.
        let by_idx = table.resolve("!1").expect("resolve by index");
        assert_eq!(by_idx.len(), 1);
        assert_eq!(by_idx[0].path, "radio/go.wav");

        let inline = table.resolve("vox/hello world").expect("inline");
        assert_eq!(inline[0].path, "vox/hello.wav");
        assert_eq!(inline[1].path, "vox/world.wav");
    }
}
