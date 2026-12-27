//! The text of a function in the Python stub, split into its parts: what it does, its arguments,
//! what it gives back, the permission it needs, notes, an example and the names of AMX Mod X.
//! `docs/api/README.md` describes the form.

/// A docstring, part by part. A part that is not there is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doc {
    /// Paragraphs. The first sentence of the first one stands in lists.
    pub text: Vec<String>,
    /// The name of each argument without stars, and what it is.
    pub args: Vec<(String, String)>,
    pub returns: String,
    pub permission: String,
    pub notes: Vec<String>,
    pub example: String,
    pub amxx: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Text,
    Args,
    Returns,
    Note,
    Example,
    Amxx,
}

const HEADS: [(&str, Part); 5] = [
    ("Args:", Part::Args),
    ("Returns:", Part::Returns),
    ("Note:", Part::Note),
    ("Example:", Part::Example),
    ("AMXX:", Part::Amxx),
];

impl Doc {
    /// Reads a docstring whose lines are already moved to the left.
    pub fn parse(source: &str) -> Self {
        let mut doc = Self::default();
        let mut part = Part::Text;
        let mut example: Vec<&str> = Vec::new();
        let mut new_paragraph = true;
        for line in source.lines() {
            if let Some(permission) = line.strip_prefix("Permission:") {
                doc.permission = permission.trim().trim_matches('`').to_string();
                (part, new_paragraph) = (Part::Text, true);
                continue;
            }
            let head = HEADS
                .iter()
                .find_map(|(head, part)| Some((line.strip_prefix(head)?, *part)));
            let mut words = line.trim();
            if let Some((rest, next)) = head {
                part = next;
                words = rest.trim();
                if part == Part::Note {
                    doc.notes.push(String::new());
                }
                if words.is_empty() {
                    continue;
                }
            }
            match part {
                Part::Text if words.is_empty() => new_paragraph = true,
                Part::Text if new_paragraph => {
                    doc.text.push(words.to_string());
                    new_paragraph = false;
                }
                Part::Text => join(doc.text.last_mut().expect("a paragraph"), words),
                Part::Args => doc.argument(line),
                Part::Returns => join(&mut doc.returns, words),
                Part::Note => join(doc.notes.last_mut().expect("a note"), words),
                Part::Example => example.push(if head.is_some() { words } else { line }),
                Part::Amxx => {
                    let names = words.split(',').map(str::trim).filter(|n| !n.is_empty());
                    doc.amxx.extend(names.map(str::to_string));
                }
            }
        }
        doc.example = to_the_left(&example.join("\n"));
        doc
    }

    /// One line of the part `Args:`: `    name: text`, or deeper what goes on from the line above.
    fn argument(&mut self, line: &str) {
        let deep = line.len() - line.trim_start().len();
        let words = line.trim();
        match (words.split_once(':'), self.args.last_mut()) {
            (Some((name, text)), last)
                if (deep <= 4 || last.is_none())
                    && name.trim_start_matches('*').chars().all(is_name) =>
            {
                let name = name.trim_start_matches('*').to_string();
                self.args.push((name, text.trim().to_string()));
            }
            (_, Some((_, text))) => join(text, words),
            _ => {}
        }
    }

    /// The first sentence, for lists and the search.
    pub fn first_sentence(&self) -> &str {
        self.text.first().map_or("", |text| first_sentence(text))
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The start of `text` up to the end of its first sentence.
pub fn first_sentence(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut code = false;
    let mut open = 0;
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            b'`' => code = !code,
            b'(' if !code => open += 1,
            b')' if !code => open -= 1,
            b'.' if !code && open <= 0 => {
                let ends = bytes.get(at + 1).is_none_or(|next| *next == b' ');
                if ends && !text[..at].ends_with("e.g") && !text[..at].ends_with("i.e") {
                    return &text[..=at];
                }
            }
            _ => {}
        }
    }
    text
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn join(text: &mut String, more: &str) {
    if !text.is_empty() && !more.is_empty() {
        text.push(' ');
    }
    text.push_str(more);
}

/// Takes away the space that all lines have in front, and empty lines at both ends.
pub fn to_the_left(text: &str) -> String {
    let deep = |line: &str| line.len() - line.trim_start().len();
    let full = text.lines().filter(|line| !line.trim().is_empty());
    let all = full.map(deep).min().unwrap_or(0);
    let lines: Vec<&str> = text
        .lines()
        .map(|line| line.get(all..).unwrap_or("").trim_end())
        .collect();
    lines.join("\n").trim_matches('\n').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
Makes a round place around `center`. It stays until the map ends.
A second line of the same paragraph.

Another paragraph: with a colon.

Args:
    center: the middle, in units of the map
    radius: how far it goes,
        in units of the map
    *more: anything
Returns:
    The number of the place, for ``remove``.
Permission: entities
Note: Only while the plugin is loaded,
    not later.
Note: A second one.
Example:
    heal = Zone(\"heal\")

    @heal.on_enter
    def came(player):
        player.chat(\"Args: none\")
AMXX: set_task, engfunc(EngFunc_SetSize)";

    #[test]
    fn a_docstring_falls_into_its_parts() {
        let doc = Doc::parse(SAMPLE);
        assert_eq!(doc.text.len(), 2, "{:?}", doc.text);
        assert!(doc.text[0].ends_with("same paragraph."));
        assert_eq!(doc.first_sentence(), "Makes a round place around `center`.");
        let names: Vec<_> = doc.args.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(names, ["center", "radius", "more"]);
        assert_eq!(doc.args[1].1, "how far it goes, in units of the map");
        assert_eq!(doc.returns, "The number of the place, for ``remove``.");
        assert_eq!(doc.permission, "entities");
        assert_eq!(
            doc.notes,
            [
                "Only while the plugin is loaded, not later.",
                "A second one."
            ]
        );
        assert!(
            doc.example
                .starts_with("heal = Zone(\"heal\")\n\n@heal.on_enter\n")
        );
        assert!(doc.example.ends_with("    player.chat(\"Args: none\")"));
        assert_eq!(doc.amxx, ["set_task", "engfunc(EngFunc_SetSize)"]);
    }

    #[test]
    fn a_plain_docstring_is_only_text() {
        let doc = Doc::parse("False if it was not there.");
        assert_eq!(doc.text, ["False if it was not there."]);
        assert!(doc.args.is_empty() && doc.example.is_empty());
        assert!(Doc::parse("").is_empty());
    }

    #[test]
    fn a_sentence_ends_at_its_full_stop() {
        assert_eq!(first_sentence("Reads `a.b`. Then more."), "Reads `a.b`.");
        assert_eq!(
            first_sentence("From 0.5 to 1.0 only."),
            "From 0.5 to 1.0 only."
        );
        assert_eq!(first_sentence("No stop at all"), "No stop at all");
        assert_eq!(
            first_sentence("Things (e.g. boxes. Or more) of it. End."),
            "Things (e.g. boxes. Or more) of it."
        );
    }
}
