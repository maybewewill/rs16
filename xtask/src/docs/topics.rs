//! Which topic an entry is in: `docs/api/topics.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Deserialize;

use super::entries::Entry;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Topic {
    pub id: String,
    pub group: String,
    pub title: String,
    pub intro: String,
    names: Vec<String>,
    /// The entries, by their number.
    #[serde(skip)]
    pub entries: Vec<usize>,
}

/// The members of these are always named: a new one must not land somewhere unseen.
const NAMED_ONE_BY_ONE: [&str; 2] = ["Mod", "Player"];

/// Every hook has its own section on the page of the events.
pub fn is_hook(entry: &Entry) -> bool {
    entry.key.starts_with("HookId.")
}

pub fn read(root: &Path, entries: &[Entry]) -> Result<Vec<Topic>, String> {
    let text = super::read_text(&root.join("docs/api/topics.toml"))?;
    parse(&text, entries).map_err(|e| format!("topics.toml: {e}"))
}

fn parse(text: &str, entries: &[Entry]) -> Result<Vec<Topic>, String> {
    #[derive(Deserialize)]
    struct File {
        topic: Vec<Topic>,
    }
    let File { mut topic } = toml::from_str(text).map_err(|e| e.to_string())?;
    let named: BTreeSet<String> = topic.iter().flat_map(|t| t.names.clone()).collect();
    let mut seen: BTreeMap<usize, String> = BTreeMap::new();
    for topic in &mut topic {
        for name in &topic.names {
            let takes = |entry: &Entry| {
                let own = |class: &str| entry.key.split_once('.').is_some_and(|k| k.0 == class);
                let whole = !NAMED_ONE_BY_ONE.contains(&name.as_str()) && own(name);
                let part = name.starts_with('_') && entry.part == *name;
                entry.key == *name || ((whole || part) && !named.contains(&entry.key))
            };
            let mut found = false;
            for (number, entry) in entries.iter().enumerate() {
                if is_hook(entry) || !takes(entry) {
                    continue;
                }
                found = true;
                if let Some(other) = seen.insert(number, topic.id.clone()) {
                    return Err(format!("{} is in {other} and in {}", entry.key, topic.id));
                }
                topic.entries.push(number);
            }
            if !found {
                return Err(format!("{}: the stub has no `{name}`", topic.id));
            }
        }
    }
    let missing = entries.iter().enumerate();
    let missing = missing.filter(|(number, e)| !seen.contains_key(number) && !is_hook(e));
    let missing: Vec<_> = missing.map(|(_, e)| e.key.as_str()).collect();
    if !missing.is_empty() {
        return Err(format!("in no topic: {}", missing.join(", ")));
    }
    Ok(topic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docs::entries;
    use crate::docs::stub::Stub;

    fn topics(text: &str) -> Result<Vec<Vec<String>>, String> {
        let stub = "class Zone:\n    def add(self) -> int: ...\n    def has(self) -> int: ...\n\
                    class _ModFiles:\n    def read(self) -> int: ...\n\
                    class Mod(_ModFiles):\n    def log(self) -> int: ...\n";
        let entries = entries::from_stub(&Stub::parse(stub).expect("a stub"));
        let named = |t: Topic| t.entries.iter().map(|i| entries[*i].key.clone()).collect();
        Ok(parse(text, &entries)?.into_iter().map(named).collect())
    }

    fn topic(id: &str, names: &str) -> String {
        format!("[[topic]]\nid='{id}'\ngroup=''\ntitle=''\nintro=''\nnames=[{names}]\n")
    }

    #[test]
    fn a_class_takes_the_members_that_no_other_topic_names() {
        let text = topic("a", "'Zone'") + &topic("b", "'Mod', 'Mod.log', 'Zone.has', '_ModFiles'");
        assert_eq!(
            topics(&text),
            Ok(vec![
                vec!["Zone".into(), "Zone.add".into()],
                vec![
                    "Mod".into(),
                    "Mod.log".into(),
                    "Zone.has".into(),
                    "Mod.read".into()
                ],
            ])
        );
    }

    #[test]
    fn a_name_that_is_missing_unknown_or_double_is_told() {
        let all = "'Zone', 'Mod.log', 'Mod.read'";
        for (names, wrong) in [
            (all.to_string(), "in no topic: Mod"),
            (
                format!("{all}, 'Mod', 'Zone.gone'"),
                "the stub has no `Zone.gone`",
            ),
            (
                format!("{all}, 'Mod', 'Mod.log'"),
                "Mod.log is in a and in a",
            ),
        ] {
            let error = topics(&topic("a", &names)).expect_err(wrong);
            assert!(error.contains(wrong), "{error}");
        }
    }
}
