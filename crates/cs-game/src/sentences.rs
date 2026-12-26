//! The game's own list of `sound/sentences.txt`: a sentence goes to the clients by its number in
//! that file, and sentences whose names differ only in the number at the end are a group.

use crate::GameState;
use cs_engine::{EdictId, EngineApi};

use crate::player::{ATTN_NORM, CHAN_VOICE};

/// Sentences and groups the original has room for, and how much of a line it reads at once.
const MAX_SENTENCES: usize = 1536;
const MAX_GROUPS: usize = 200;
const LINE: usize = 510;
/// Of a group only so many are picked at random.
const MAX_PICKED: usize = 32;

#[derive(Debug, Clone, Default)]
struct Group {
    name: String,
    count: usize,
    /// The numbers not yet said since the group was mixed the last time, the next one last.
    left: Vec<usize>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Sentences {
    names: Vec<String>,
    groups: Vec<Group>,
    /// `CTalkMonster::g_talkWaitTime`: until then no other speaker says anything. The original
    /// keeps it when the map changes and the time starts again, which silences the next map.
    pub(crate) talk_wait: f64,
}

impl Sentences {
    /// `SENTENCEG_Init` (mp.dll `0x100AD660`).
    pub(crate) fn parse(text: &[u8]) -> Self {
        let mut out = Self::default();
        // A line that is longer goes on as if it were the next one.
        let lines = text.split_inclusive(|&b| b == b'\n');
        for line in lines.flat_map(|line| line.chunks(LINE)) {
            let line = line.split(|&b| b == 0).next().unwrap_or_default();
            let line = String::from_utf8_lossy(line);
            let line = line.trim_start_matches(' ');
            let Some((name, _)) = line.split_once(' ') else {
                continue;
            };
            if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            if out.names.len() > MAX_SENTENCES {
                tracing::warn!("too many sentences in sentences.txt");
                break;
            }
            out.names.push(name.to_string());
            let group = name.trim_end_matches(|c: char| c.is_ascii_digit());
            if group.len() == name.len() {
                continue;
            }
            if let Some(last) = out.groups.last_mut().filter(|last| last.name == group) {
                last.count += 1;
            } else if out.groups.len() < MAX_GROUPS {
                out.groups.push(Group {
                    name: group.to_string(),
                    count: 1,
                    left: Vec::new(),
                });
            } else {
                tracing::warn!("too many sentence groups in sentences.txt");
                break;
            }
        }
        out
    }

    /// `SENTENCEG_Lookup` (`0x100ADA10`): the sample `!12` for the sentence `!NAME`.
    pub(crate) fn sample(&self, sentence: &str) -> Option<String> {
        let name = sentence.strip_prefix('!')?;
        let number = self
            .names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))?;
        Some(format!("!{number}"))
    }

    fn group(&self, name: &str) -> Option<usize> {
        self.groups.iter().position(|group| group.name == name)
    }

    /// `USENTENCEG_Pick` (`0x100AF0A0`): one of the group at random, none twice before all had
    /// their turn.
    fn pick(&mut self, group: usize, mut random: impl FnMut(i32, i32) -> i32) -> Option<String> {
        let group = self.groups.get_mut(group)?;
        if group.left.is_empty() {
            let count = group.count.min(MAX_PICKED);
            group.left = (0..count).collect();
            // `USENTENCEG_InitLRU` (`0x100AF020`) swaps four times as often.
            for _ in 0..count * 4 {
                let mut any = || random(0, count as i32 - 1) as usize;
                let (a, b) = (any(), any());
                group.left.swap(a, b);
            }
        }
        let number = group.left.pop()?;
        Some(format!("!{}{number}", group.name))
    }
}

/// `EMIT_SOUND_DYN` (`0x100AC1A0`) of a sentence by its name.
fn say(g: &GameState, eng: &mut EngineApi<'_>, id: EdictId, name: &str, volume: f32, atten: f32) {
    if let Some(sample) = g.sentences.sample(name) {
        eng.emit_sound_flags(id, CHAN_VOICE.into(), &sample, volume, atten, 0, 100);
    } else {
        tracing::debug!(name, "not in sentences.txt");
    }
}

/// `SENTENCEG_PlayRndSz` (`0x100ADAD0`): says one of the group. False for a group nobody knows.
pub(crate) fn play_random(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    id: EdictId,
    group: &str,
    volume: f32,
    attenuation: f32,
) -> bool {
    let Some(group) = g.sentences.group(group) else {
        return false;
    };
    let rng = &mut g.rng;
    let picked = g
        .sentences
        .pick(group, |low, high| crate::random_in(rng, low, high));
    if let Some(name) = picked {
        say(g, eng, id, &name, volume, attenuation);
    }
    true
}

/// `SENTENCEG_PlaySequentialSz` (`0x100ADB80`) as doors use it: says the sentence `number` of the
/// group, the last one when there are not so many, and gives the number that is next, or -1 for a
/// group nobody knows.
pub(crate) fn play_next(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    id: EdictId,
    group: &str,
    number: i32,
) -> i32 {
    let Some(found) = g.sentences.group(group) else {
        return -1;
    };
    let number = number.min(g.sentences.groups[found].count as i32 - 1);
    let name = format!("!{group}{number}");
    say(g, eng, id, &name, 0.85, ATTN_NORM);
    number + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &[u8] =
        b"// a comment\r\n\r\nHELLO vox/hello\r\n  NA0 access denied\r\nNA1 no\r\nNA2 never\r\n\
        EA0 access granted\r\nNOBODY\r\n9LIVES cat\r\n\tTAB0 x\r\n";

    #[test]
    fn sentences_are_numbered_by_their_place_and_grouped_by_their_names() {
        let list = Sentences::parse(TEXT);
        assert_eq!(list.names, ["HELLO", "NA0", "NA1", "NA2", "EA0"]);
        assert_eq!(list.sample("!na1").as_deref(), Some("!2"));
        assert_eq!((list.sample("!NA3"), list.sample("NA1")), (None, None));
        let groups: Vec<_> = list.groups.iter().map(|g| (&*g.name, g.count)).collect();
        assert_eq!(groups, [("NA", 3), ("EA", 1)]);
    }

    #[test]
    fn a_group_says_everything_once_before_it_repeats() {
        let mut list = Sentences::parse(TEXT);
        let group = list.group("NA").expect("the group");
        let mut rng = 7;
        for _ in 0..5 {
            let mut round: Vec<String> = (0..3)
                .filter_map(|_| list.pick(group, |a, b| crate::random_in(&mut rng, a, b)))
                .collect();
            round.sort();
            assert_eq!(round, ["!NA0", "!NA1", "!NA2"]);
        }
    }
}
