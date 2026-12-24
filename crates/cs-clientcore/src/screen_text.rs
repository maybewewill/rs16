//! The texts of `TE_TEXTMESSAGE` and the director in the slots of `CHudMessage` (client.dll
//! 0x10036e70, 0x10036fd0, 0x100369f0).

/// Slots of the element.
const SLOTS: usize = 16;
/// Channels of the engine; the channel of a message counts modulo these (hw.dll 0x101ade70).
const CHANNELS: u8 = 4;
/// Texts of the director that are kept, one after the other (client.dll 0x10054b70).
const DIRECTOR_TEXTS: u8 = 8;
/// Bytes kept of a channel's and of a director's text.
const CHANNEL_BYTES: usize = 511;
const DIRECTOR_BYTES: usize = 127;

/// One text as `client_textmessage_t` describes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ScreenText {
    /// Parts of the screen. `-1` centres; other negative values count from the far edge.
    pub position: [f32; 2],
    /// 0 fades, 1 fades and flickers, 2 writes one character after the other.
    pub effect: u8,
    pub color1: [u8; 3],
    pub color2: [u8; 3],
    /// Seconds; those of one character with effect 2.
    pub fadein: f32,
    pub fadeout: f32,
    pub holdtime: f32,
    pub fxtime: f32,
    pub text: String,
}

impl ScreenText {
    /// Seconds from the start to the end. A written text counts its bytes.
    pub fn duration(&self) -> f32 {
        let written = if self.effect == 2 {
            self.text.len().max(1) as f32 * self.fadein
        } else {
            self.fadein
        };
        written + self.holdtime + self.fadeout
    }

    fn cut(mut self, bytes: usize) -> Self {
        let mut end = self.text.len().min(bytes);
        while !self.text.is_char_boundary(end) {
            end -= 1;
        }
        self.text.truncate(end);
        self
    }
}

/// Where a text is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextPlace {
    /// A channel of `TE_TEXTMESSAGE`.
    Channel(u8),
    /// One of the director's texts.
    Director(u8),
}

impl TextPlace {
    fn index(self) -> usize {
        usize::from(match self {
            Self::Channel(n) => n,
            Self::Director(n) => CHANNELS + n,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Slot {
    place: TextPlace,
    since: f64,
}

/// A slot points at the place of its text. A second text on a channel therefore shows in the slot
/// of the first one too, until that one's time is over: the letters are added twice and look
/// brighter.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ScreenTexts {
    texts: [ScreenText; (CHANNELS + DIRECTOR_TEXTS) as usize],
    next_director: u8,
    slots: Vec<Slot>,
}

impl ScreenTexts {
    /// A `TE_TEXTMESSAGE`. `time` is that of the last picture.
    pub fn channel(&mut self, channel: u8, text: ScreenText, time: f64) {
        let place = TextPlace::Channel(channel % CHANNELS);
        self.add(place, text.cut(CHANNEL_BYTES), time);
    }

    /// A `DRC_CMD_MESSAGE`. `time` is that of the last picture.
    pub fn director(&mut self, text: ScreenText, time: f64) {
        let place = TextPlace::Director(self.next_director);
        self.next_director = (self.next_director + 1) % DIRECTOR_TEXTS;
        self.add(place, text.cut(DIRECTOR_BYTES), time);
    }

    fn add(&mut self, place: TextPlace, text: ScreenText, since: f64) {
        self.texts[place.index()] = text;
        // With no slot left the text only changes where it already shows.
        if self.slots.len() < SLOTS {
            self.slots.push(Slot { place, since });
        }
    }

    /// Empties the slots whose time is over in the picture of `now`. `last` is the time of the
    /// picture before.
    pub fn step(&mut self, now: f64, last: f64) {
        let texts = &self.texts;
        self.slots.retain_mut(|slot| {
            // The clock went back.
            if slot.since > now {
                slot.since = last + now - slot.since + 0.2;
            }
            (now - slot.since) as f32 <= texts[slot.place.index()].duration()
        });
    }

    /// Empties every slot (`CHudMessage::Reset`, client.dll 0x100378f0).
    pub fn clear(&mut self) {
        self.slots.clear();
    }

    /// What the slots show, and since when.
    pub fn shown(&self) -> impl Iterator<Item = (TextPlace, &ScreenText, f64)> {
        self.slots
            .iter()
            .map(|slot| (slot.place, &self.texts[slot.place.index()], slot.since))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str, holdtime: f32) -> ScreenText {
        ScreenText {
            holdtime,
            text: text.into(),
            ..ScreenText::default()
        }
    }

    /// `text@start` of each slot.
    fn shown(texts: &ScreenTexts) -> Vec<String> {
        let row = |(_, text, since): (_, &ScreenText, _)| format!("{}@{since}", text.text);
        texts.shown().map(row).collect()
    }

    /// Seen in the original: a text sent every two seconds that holds for three is brighter for
    /// one second out of two.
    #[test]
    fn a_channel_sent_again_shows_twice_until_the_first_is_over() {
        let mut texts = ScreenTexts::default();
        texts.channel(4, text("one", 3.0), 10.0);
        texts.step(11.9, 11.8);
        assert_eq!(shown(&texts), ["one@10"]);
        texts.channel(0, text("two", 3.0), 12.0);
        texts.step(12.5, 12.4);
        assert_eq!(shown(&texts), ["two@10", "two@12"]);
        texts.step(13.1, 13.0);
        assert_eq!(shown(&texts), ["two@12"]);
        // The new text decides how long the old slot stays.
        texts.channel(0, text("", 0.0), 13.1);
        texts.step(13.2, 13.1);
        assert!(shown(&texts).is_empty());
    }

    #[test]
    fn channels_and_the_director_have_places_of_their_own() {
        let mut texts = ScreenTexts::default();
        texts.channel(1, text("channel", 5.0), 0.0);
        for n in 0..9 {
            texts.director(text(&format!("d{n}"), 5.0), f64::from(n));
        }
        // The ninth took the place of the first.
        let want = "channel@0 d8@0 d1@1 d2@2 d3@3 d4@4 d5@5 d6@6 d7@7 d8@8";
        assert_eq!(shown(&texts).join(" "), want);
        texts.clear();
        assert_eq!(texts.shown().count(), 0);
    }

    #[test]
    fn a_seventeenth_text_only_changes_what_shows() {
        let mut texts = ScreenTexts::default();
        for n in 0..20 {
            texts.channel(2, text(&n.to_string(), 9.0), f64::from(n));
        }
        assert_eq!(texts.shown().count(), 16);
        assert!(shown(&texts).iter().all(|row| row.starts_with("19@")));
        texts.step(20.0, 19.9);
        assert_eq!(shown(&texts)[0], "19@11");
    }

    #[test]
    fn a_written_text_counts_its_bytes_and_long_ones_are_cut() {
        let written = ScreenText {
            effect: 2,
            fadein: 0.1,
            fxtime: 9.0,
            ..text("ABCDEFGHIJ", 1.0)
        };
        assert_eq!(written.duration(), 2.0);
        let mut texts = ScreenTexts::default();
        texts.channel(0, text(&"x".repeat(600), 1.0), 0.0);
        texts.director(text(&"\u{e9}".repeat(100), 1.0), 0.0);
        let sizes: Vec<usize> = texts.shown().map(|row| row.1.text.len()).collect();
        assert_eq!(sizes, [511, 126]);
    }

    #[test]
    fn a_clock_that_goes_back_does_not_keep_a_text_for_ever() {
        let mut texts = ScreenTexts::default();
        texts.channel(0, text("x", 1.0), 100.0);
        texts.step(5.0, 100.5);
        let mut now = 5.0;
        while texts.shown().count() > 0 {
            texts.step(now + 0.1, now);
            now += 0.1;
            assert!(now < 8.0);
        }
    }
}
