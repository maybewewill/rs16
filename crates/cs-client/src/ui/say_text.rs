//! The chat lines at the lower left (`CHudSayText`, client.dll 0x10063930 to 0x100649f0): five
//! places from the top down. The top line leaves when its time is over and the others move up.

use egui::Color32;

/// Places on the screen.
pub const CHAT_LINES: usize = 5;
/// Distance of the text from the left edge.
pub const CHAT_LEFT: f32 = 10.0;

/// A formatted chat line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HudChatEntry {
    pub text: String,
    /// The sender's team.
    pub team: Option<String>,
    /// The sender's name. Without a sender the whole line has the colour of `con_color`.
    pub sender: Option<String>,
}

/// The lines shown now.
#[derive(Debug, Clone, Default)]
pub struct ChatLines {
    entries: Vec<HudChatEntry>,
    /// When the top line leaves.
    scroll_at: f64,
    /// The last line came while the player watched somebody: the block stands above the bottom bar.
    over_bar: bool,
}

impl ChatLines {
    pub fn entries(&self) -> &[HudChatEntry] {
        &self.entries
    }

    pub fn over_bar(&self) -> bool {
        self.over_bar
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Adds a line below the others (0x10064340). Returns the text of a line that had to leave,
    /// which goes to the console.
    pub fn push(
        &mut self,
        entry: HudChatEntry,
        now: f64,
        life: f64,
        watching: bool,
    ) -> Option<String> {
        let left = (self.entries.len() >= CHAT_LINES).then(|| self.scroll());
        if self.entries.is_empty() {
            self.scroll_at = now + life;
        }
        self.entries.push(entry);
        self.over_bar = watching;
        left
    }

    /// One frame (0x10063930). Every line stays `life` seconds (`hud_saytext_time`) after the one
    /// before it left. Returns the text for the console.
    pub fn step(&mut self, now: f64, life: f64) -> Option<String> {
        self.scroll_at = self.scroll_at.min(now + life);
        if self.entries.is_empty() || now < self.scroll_at {
            return None;
        }
        self.scroll_at = now + life;
        Some(self.scroll())
    }

    fn scroll(&mut self) -> String {
        plain(&self.entries.remove(0).text) + "\n"
    }
}

/// The text without colour codes.
fn plain(text: &str) -> String {
    text.replace(['\x01', '\x02', '\x03', '\x04', '\x05'], "")
}

#[derive(Debug, Clone, PartialEq)]
pub struct SayTextSpan {
    pub color: Color32,
    pub text: String,
}

/// The coloured parts of a line (0x10063640). `\x02` at the start colours everything up to the end
/// of the sender's name; `\x01`, `\x03` or `\x04` at the start lets these three codes switch
/// between the normal, the team and the green colour. Any other line has one colour.
pub fn say_text_spans(
    entry: &HudChatEntry,
    normal: Color32,
    team: Color32,
    green: Color32,
) -> Vec<SayTextSpan> {
    let span = |color, text: &str| SayTextSpan {
        color,
        text: plain(text),
    };
    let line = entry.text.as_str();
    let mut spans = Vec::new();
    match (&entry.sender, line.chars().next()) {
        (Some(name), Some('\x02')) if !name.is_empty() && line.contains(name.as_str()) => {
            let end = line.find(name.as_str()).unwrap_or(0) + name.len();
            spans.push(span(team, &line[..end]));
            spans.push(span(normal, &line[end..]));
        }
        (Some(_), Some('\x01' | '\x03' | '\x04')) => {
            for part in
                line.split_inclusive(['\x01', '\x03', '\x04'])
                    .scan(normal, |color, part| {
                        let own = *color;
                        match part.chars().next_back() {
                            Some('\x01') => *color = normal,
                            Some('\x03') => *color = team,
                            Some('\x04') => *color = green,
                            _ => {}
                        }
                        Some(span(own, part))
                    })
            {
                spans.push(part);
            }
        }
        _ => spans.push(span(normal, line)),
    }
    spans.retain(|s| !s.text.is_empty());
    spans
}

/// Breaks a line that is wider than `max_width` at its last space that fits (0x10063c50). The rest
/// keeps the space, or gets one, and has the normal colour.
pub fn wrap_spans(
    spans: Vec<SayTextSpan>,
    normal: Color32,
    max_width: f32,
    width: &mut dyn FnMut(&str) -> f32,
) -> Vec<Vec<SayTextSpan>> {
    let mut lines = Vec::new();
    let mut rest = spans;
    while lines.len() < CHAT_LINES {
        let text: String = rest.iter().map(|s| s.text.as_str()).collect();
        if width(&text) <= max_width {
            break;
        }
        let mut used = 0.0;
        let mut space = None;
        let mut end = 0;
        let mut buf = [0u8; 4];
        for (at, c) in text.char_indices() {
            if c == ' ' && at > 0 {
                space = Some(at);
            }
            used += width(c.encode_utf8(&mut buf));
            if used > max_width {
                break;
            }
            end = at;
        }
        let cut = space.unwrap_or(end);
        if cut == 0 {
            break;
        }
        let tail = &text[cut..];
        let next = if tail.starts_with(' ') {
            tail.to_string()
        } else {
            format!(" {tail}")
        };
        let mut left = cut;
        let mut line = Vec::new();
        for mut s in rest {
            if left == 0 {
                break;
            }
            s.text.truncate(left);
            left -= s.text.len();
            line.push(s);
        }
        lines.push(line);
        rest = vec![SayTextSpan {
            color: normal,
            text: next,
        }];
    }
    lines.push(rest);
    lines
}

/// Top of the first line: the block of five lines and a half ends above the bottom numbers, or
/// above the bottom bar of a spectator.
pub fn chat_top(screen_h: f32, digit_h: f32, line_h: f32, over_bar: bool) -> f32 {
    let base = if over_bar {
        // `bottombarblank` is 64 of 480 units high.
        screen_h - (screen_h * 64.0 / 480.0).floor() - 4.0
    } else {
        screen_h - (digit_h * 2.75).floor()
    };
    base - CHAT_LINES as f32 * line_h - (line_h * 0.5).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORMAL: Color32 = Color32::from_rgb(255, 180, 30);
    const TEAM: Color32 = Color32::from_rgb(153, 204, 255);
    const GREEN: Color32 = Color32::from_rgb(0, 204, 0);

    fn entry(text: &str, sender: Option<&str>) -> HudChatEntry {
        HudChatEntry {
            text: text.into(),
            team: None,
            sender: sender.map(str::to_string),
        }
    }

    fn spans(text: &str, sender: Option<&str>) -> Vec<(Color32, String)> {
        say_text_spans(&entry(text, sender), NORMAL, TEAM, GREEN)
            .into_iter()
            .map(|s| (s.color, s.text))
            .collect()
    }

    #[test]
    fn colours_follow_the_first_code_of_the_line() {
        let part = |c, t: &str| (c, t.to_string());
        assert_eq!(
            spans("\x02Al :  x :  hi", Some("Al :  x")),
            [part(TEAM, "Al :  x"), part(NORMAL, " :  hi")]
        );
        assert_eq!(
            spans("\x01(CT) \x03Bob\x01 :  \x04green", Some("Bob")),
            [
                part(NORMAL, "(CT) "),
                part(TEAM, "Bob"),
                part(NORMAL, " :  "),
                part(GREEN, "green")
            ]
        );
        let radio = "Bob (RADIO): Cover Me!";
        assert_eq!(spans(radio, Some("Bob")), [part(NORMAL, radio)]);
        // The server itself has no name and no colour.
        assert_eq!(spans("\x02Bob :  hi", None), [part(NORMAL, "Bob :  hi")]);
        assert_eq!(spans("\x03Bob", None), [part(NORMAL, "Bob")]);
    }

    #[test]
    fn the_top_line_leaves_and_the_next_gets_its_own_time() {
        let mut chat = ChatLines::default();
        let shown = |c: &ChatLines| {
            c.entries()
                .iter()
                .map(|e| e.text.clone())
                .collect::<String>()
        };
        assert_eq!(chat.push(entry("\x02a", None), 10.0, 5.0, false), None);
        assert_eq!(chat.push(entry("b", None), 11.0, 5.0, true), None);
        assert!(chat.over_bar());
        assert_eq!(chat.step(14.9, 5.0), None);
        assert_eq!(chat.step(15.0, 5.0).as_deref(), Some("a\n"));
        assert_eq!(chat.step(19.9, 5.0), None);
        assert_eq!(chat.step(20.0, 5.0).as_deref(), Some("b\n"));
        assert_eq!(chat.step(30.0, 5.0), None);
        for (i, text) in ["1", "2", "3", "4", "5"].iter().enumerate() {
            assert_eq!(
                chat.push(entry(text, None), 30.0 + i as f64, 5.0, false),
                None
            );
        }
        // A sixth line pushes the first out and leaves the time of the block alone.
        let left = chat.push(entry("6", None), 34.5, 5.0, false);
        assert_eq!(
            (left.as_deref(), shown(&chat).as_str()),
            (Some("1\n"), "23456")
        );
        assert_eq!(chat.step(35.0, 5.0).as_deref(), Some("2\n"));
        assert_eq!(chat.step(35.1, 0.0).as_deref(), Some("3\n"));
    }

    #[test]
    fn long_lines_break_at_a_space_and_lose_the_team_colour() {
        let text = |lines: Vec<Vec<SayTextSpan>>| -> Vec<String> {
            lines
                .iter()
                .map(|l| l.iter().map(|s| s.text.as_str()).collect())
                .collect()
        };
        let mut width = |s: &str| s.len() as f32;
        let line = |t: &str| say_text_spans(&entry(t, Some("Bob")), NORMAL, TEAM, GREEN);
        let wrapped = wrap_spans(line("\x02Bob :  one two"), NORMAL, 10.0, &mut width);
        assert_eq!(wrapped[0][0].color, TEAM);
        assert_eq!(wrapped[1][0].color, NORMAL);
        assert_eq!(text(wrapped), ["Bob :  one", " two"]);
        let solid = wrap_spans(line("abcdefgh"), NORMAL, 6.0, &mut width);
        assert_eq!(text(solid), ["abcde", " fgh"]);
        let short = wrap_spans(line("abc"), NORMAL, 6.0, &mut width);
        assert_eq!(text(short), ["abc"]);
    }

    #[test]
    fn the_block_stands_where_retail_puts_it() {
        // 1280x800: 25 pixel digits, 15 pixel lines.
        assert_eq!(chat_top(800.0, 25.0, 15.0, false), 650.0);
        assert_eq!(chat_top(800.0, 25.0, 15.0, true), 608.0);
    }
}
