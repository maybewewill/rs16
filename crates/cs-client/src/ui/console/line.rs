//! The line typed into the console and what is suggested for it (`CGameConsoleDialog`,
//! GameUI.dll 0x10029500 to 0x10029c50).

use cs_cvar::CompletionEntry;

/// The list shows so many entries; "..." stands for the rest.
const SHOWN: usize = 6;

#[derive(Default)]
pub(super) struct TypedLine {
    pub text: String,
    /// What fits to what was typed itself.
    list: Vec<CompletionEntry>,
    /// The entry the next key takes.
    next: isize,
    /// A key has put an entry in and nothing was typed since.
    filled: bool,
    pub menu: bool,
}

impl TypedLine {
    /// Something was typed into the line. A blank behind a half word takes the first entry.
    pub fn typed(&mut self, suggest: impl FnOnce(&str) -> Vec<CompletionEntry>) {
        if !self.filled && self.text.ends_with(' ') {
            self.next = 0;
            self.complete(false);
        }
        self.filled = false;
        self.list = suggest(&self.text);
        self.menu = !self.list.is_empty();
    }

    /// Tab and the arrow down put the next entry in, Shift+Tab and the arrow up the one before.
    pub fn complete(&mut self, back: bool) {
        if !self.filled {
            self.next = 0;
            self.filled = true;
        }
        let count = self.list.len() as isize;
        if back {
            self.next -= 2;
            if self.next < 0 {
                self.next = count - 1;
            }
        }
        if !(0..count).contains(&self.next) {
            self.next = 0;
        }
        let Some(entry) = self.list.get(self.next as usize) else {
            return;
        };
        self.text.clone_from(&entry.fill);
        if !self.text.contains(' ') {
            self.text.push(' ');
        }
        self.next += 1;
    }

    /// The rows of the list.
    pub fn rows(&self) -> impl Iterator<Item = &str> {
        let entries = self.list.iter().take(SHOWN);
        let rest = (self.list.len() > SHOWN).then_some("...");
        entries.map(|entry| entry.display.as_str()).chain(rest)
    }

    /// A click on a row takes it as it is shown; the "..." does nothing.
    pub fn click(&mut self, row: usize) -> bool {
        let Some(entry) = self.list.get(row).filter(|_| row < SHOWN) else {
            return false;
        };
        self.text = format!("{} ", entry.display);
        self.menu = false;
        true
    }

    /// The line was sent: `lines` are the lines sent so far.
    pub fn sent(&mut self, lines: Vec<CompletionEntry>) {
        self.text.clear();
        self.list = lines;
        self.next = 0;
        self.filled = false;
        self.menu = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(names: &[&str]) -> Vec<CompletionEntry> {
        let entry = |name: &&str| CompletionEntry {
            fill: name.split(" =").next().unwrap().to_string(),
            display: name.replace(" =", " "),
            is_cvar: name.contains(" ="),
        };
        names.iter().map(entry).collect()
    }

    fn typed(line: &mut TypedLine, text: &str, names: &[&str]) {
        line.text = text.to_string();
        line.typed(|_| entries(names));
    }

    /// The scene `con5` of the original.
    #[test]
    fn keys_walk_through_the_list_and_start_again() {
        let mut line = TypedLine::default();
        typed(&mut line, "cl", &["cl_messages", "clear", "cl_bob =0"]);
        assert!(line.menu);
        let mut walk = |back: bool| {
            line.complete(back);
            line.text.clone()
        };
        assert_eq!(walk(false), "cl_messages ");
        assert_eq!(walk(false), "clear ");
        assert_eq!(walk(false), "cl_bob ");
        assert_eq!(walk(false), "cl_messages ");
        assert_eq!(walk(true), "cl_bob ");
        assert_eq!(walk(true), "clear ");
        assert!(line.menu, "the list stays open");
        // The first key up takes the last entry.
        typed(&mut line, "cl", &["cl_messages", "clear"]);
        line.complete(true);
        assert_eq!(line.text, "clear ");
    }

    #[test]
    fn a_blank_completes_a_half_word_but_not_a_filled_one() {
        let mut line = TypedLine::default();
        typed(&mut line, "bin", &["bind"]);
        typed(&mut line, "bin ", &[]);
        assert_eq!((line.text.as_str(), line.menu), ("bind ", false));
        typed(&mut line, "cl", &["clear", "cl_bob =0"]);
        line.complete(false);
        typed(&mut line, "clear  ", &[]);
        assert_eq!(line.text, "clear  ");
        // Nothing fits: the text stays.
        typed(&mut line, "zzz", &[]);
        line.complete(false);
        assert_eq!(line.text, "zzz");
    }

    #[test]
    fn six_entries_are_shown_and_a_click_takes_one_with_its_value() {
        let mut line = TypedLine::default();
        let names = ["a", "b =5", "c", "d", "e", "f", "g"];
        typed(&mut line, "x", &names);
        let rows: Vec<_> = line.rows().map(String::from).collect();
        assert_eq!(rows, ["a", "b 5", "c", "d", "e", "f", "..."]);
        assert!(!line.click(6));
        assert!(line.menu);
        assert!(line.click(1));
        assert_eq!((line.text.as_str(), line.menu), ("b 5 ", false));
        typed(&mut line, "x", &names[..6]);
        assert_eq!(line.rows().count(), 6);
    }

    #[test]
    fn after_a_line_was_sent_the_arrow_up_brings_the_newest() {
        let mut line = TypedLine::default();
        typed(&mut line, "path", &["path"]);
        line.sent(entries(&["cmdlist", "echo a", "path"]));
        assert!(line.text.is_empty() && !line.menu);
        line.complete(true);
        assert_eq!(line.text, "path ");
        line.complete(true);
        // A line of several words gets no blank.
        assert_eq!(line.text, "echo a");
    }
}
