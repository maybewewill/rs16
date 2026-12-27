//! The reference against its sources: nothing is missing, nothing is said twice, and what the text
//! says is what the server does.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use cs_mod_api::{HookId, HookPhase};
use cs_mod_py::PySourceSyntaxCheck;

use super::amxx;
use super::entries::Sort;
use super::events::{Events, GROUPS};
use super::reference::Reference;
use super::sdk::Kit;
use super::{read_text, start, topics};

fn root() -> PathBuf {
    super::workspace_root()
}

fn reference() -> Reference {
    Reference::read(&root()).expect("the reference")
}

/// `Class.member` for everything in the stub, found without the reader of the stub: a class or a
/// member stands at the start of its line.
fn names_in_the_stub() -> BTreeSet<String> {
    let text = read_text(&root().join("sdk/python/cs16.pyi")).expect("the stub");
    let mut class = String::new();
    let mut names = BTreeSet::new();
    let mut in_docstring = false;
    for line in text.lines() {
        let quotes = line.matches("\"\"\"").count();
        if in_docstring || quotes > 0 {
            in_docstring ^= quotes % 2 == 1;
            continue;
        }
        let word = |text: &str| -> String {
            let letters = text
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_');
            letters.collect()
        };
        if let Some(rest) = line.strip_prefix("class ") {
            let name = word(rest);
            class = super::entries::public_class(&name)
                .unwrap_or("")
                .to_string();
            if class == name {
                names.insert(name);
            }
        } else if let Some(member) = line.strip_prefix("    ")
            && !member.starts_with([' ', '@', '#', ')'])
            && !class.is_empty()
        {
            let is_function = member.strip_prefix("def ");
            let name = word(is_function.unwrap_or(member));
            let is_field = member[name.len()..].starts_with([':', ' ']);
            if (is_function.is_some() || is_field) && !name.is_empty() && name != "__init__" {
                names.insert(format!("{class}.{name}"));
            }
        } else if line.starts_with(|c: char| c.is_alphabetic()) {
            class.clear();
        }
    }
    names
}

#[test]
fn everything_in_the_stub_stands_on_exactly_one_page() {
    let reference = reference();
    let names = names_in_the_stub();
    assert!(names.len() > 900, "{}", names.len());
    let entries: BTreeSet<String> = reference.entries.iter().map(|e| e.key.clone()).collect();
    let missing: Vec<_> = names.symmetric_difference(&entries).collect();
    assert!(missing.is_empty(), "in only one of both: {missing:?}");

    let mut pages = reference.pages();
    // The overview only has the topics.
    pages.retain(|p| p.path != "api/index.html");
    pages.push(Events::read(&root()).expect("events").page(&reference));
    let mut wrong = Vec::new();
    for entry in &reference.entries {
        let id = match topics::is_hook(entry) {
            true => super::reference::hook_name(entry),
            false => entry.id.clone(),
        };
        let id = format!("id=\"{id}\"");
        let on: Vec<_> = pages.iter().filter(|p| p.main.contains(&id)).collect();
        let times: usize = on.iter().map(|p| p.main.matches(&id).count()).sum();
        if times != 1 {
            let on: Vec<_> = on.iter().map(|p| &p.path).collect();
            wrong.push(format!("{} {times} times on {on:?}", entry.key));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Fields and constants may be without an example.
#[test]
fn every_entry_says_what_it_does_with_all_its_parameters_and_an_example() {
    let mut wrong = Vec::new();
    for entry in &reference().entries {
        let doc = &entry.doc;
        if doc.is_empty() {
            wrong.push(format!("{}: no text", entry.key));
        }
        let told: BTreeSet<&str> = doc.args.iter().map(|a| a.0.trim_matches('*')).collect();
        let taken: BTreeSet<&str> = entry.params.iter().map(|p| p.0.trim_matches('*')).collect();
        let taken: BTreeSet<&str> = taken
            .into_iter()
            .filter(|p| !matches!(*p, "" | "/"))
            .collect();
        for name in taken.symmetric_difference(&told) {
            wrong.push(format!(
                "{}: `{name}` is only in the text or only in the code",
                entry.key
            ));
        }
        for (name, text) in &doc.args {
            if text.is_empty() {
                wrong.push(format!("{}: nothing about `{name}`", entry.key));
            }
        }
        if entry.sort == Sort::Function && doc.example.is_empty() {
            wrong.push(format!("{}: no example", entry.key));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} are wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn the_text_names_the_permission_that_the_server_asks_for() {
    let mut wrong = Vec::new();
    for entry in &reference().entries {
        let server = entry.permission.as_deref().unwrap_or("");
        let text = entry.doc.permission.as_str();
        // One of two permissions is enough: a note tells the other one.
        let one_of_two = server.split(" or ").any(|p| p == text)
            && server
                .split(" or ")
                .all(|p| p == text || entry.doc.notes.iter().any(|n| n.contains(p)));
        // The host is a part of the name: `http:<host>`.
        let text = text.strip_suffix(":<host>").unwrap_or(text);
        if entry.sort != Sort::Class && server != text && !one_of_two {
            wrong.push(format!("{}: {server:?}, text {text:?}", entry.key));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} are wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The example as the body of a function: only its form is checked, not the names in it.
fn check(name: &str, example: &str) -> Result<(), String> {
    let body: Vec<String> = example.lines().map(|l| format!("    {l}")).collect();
    let source = format!("def example():\n{}\n    pass\n", body.join("\n"));
    let report = PySourceSyntaxCheck::check("example.py", &source);
    report
        .map(|_| ())
        .map_err(|e| format!("{name}: {e}\n{example}"))
}

#[test]
fn every_example_is_python_that_the_server_reads() {
    let mut wrong = Vec::new();
    let reference = reference();
    for entry in reference
        .entries
        .iter()
        .filter(|e| !e.doc.example.is_empty())
    {
        wrong.extend(check(&entry.key, &entry.doc.example).err());
    }
    for (name, hook) in &Events::read(&root()).expect("events").hooks {
        wrong.extend(check(name, &hook.example).err());
    }
    assert!(
        wrong.is_empty(),
        "{} are wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );

    let first = PySourceSyntaxCheck::check("hello.py", start::PLUGIN).expect("the first plugin");
    assert_eq!(first.meta.id.as_deref(), Some("hello"));
    assert!(first.hook_count + first.chat_command_count > 0);
}

#[test]
fn every_event_has_its_text_its_fields_and_a_place_on_the_page() {
    let reference = reference();
    let events = Events::read(&root()).expect("events");
    let all: BTreeSet<&str> = HookId::ALL.iter().map(|h| h.as_name()).collect();
    let told: BTreeSet<&str> = events.hooks.keys().map(String::as_str).collect();
    assert_eq!(all, told);
    let groups: Vec<&str> = GROUPS.iter().flat_map(|g| g.1.iter().copied()).collect();
    assert_eq!(groups.len(), all.len(), "a hook stands in two groups");
    assert_eq!(groups.into_iter().collect::<BTreeSet<_>>(), all);

    let page = events.page(&reference).main;
    for hook in HookId::ALL {
        let name = hook.as_name();
        assert!(
            page.contains(&format!("<section class=\"fn\" id=\"{name}\">")),
            "{name}"
        );
        for field in events.fields(name, &reference) {
            assert!(
                !field.ty.is_empty() && !field.text.is_empty(),
                "{name}: {}",
                field.name
            );
        }
        let hook_of = &events.hooks[name];
        for change in &hook_of.change {
            let known = events.fields(name, &reference);
            assert!(
                known.iter().any(|f| f.name == change),
                "{name}: {change} is no field of it"
            );
            assert!(
                hook.is_called(HookPhase::Pre),
                "{name}: {change} is changed too late"
            );
        }
    }
}

#[test]
fn every_name_of_amx_mod_x_that_we_have_leads_to_our_function() {
    let reference = reference();
    let names = amxx::read(&root(), &reference).expect("the table");
    assert!(names.len() > 1400, "{}", names.len());
    let mut by_status: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut without = Vec::new();
    for name in &names {
        let count = by_status.entry(&name.status).or_default();
        count.0 += 1;
        match &name.key {
            Some(key) => {
                count.1 += 1;
                assert!(reference.places.contains_key(key), "{}: {key}", name.name);
            }
            None if name.status == "have" => without.push(&name.name),
            None => {}
        }
    }
    println!("{by_status:?}");
    assert!(without.is_empty(), "{without:?}");
}

#[test]
fn the_prompt_for_an_ai_has_every_function() {
    let reference = reference();
    let events = Events::read(&root()).expect("events");
    let prompt = super::ai::prompt(&root(), &reference, &events).expect("the prompt");
    let (_, interface) = prompt.split_once("The interface:").expect("the interface");
    let mut missing = Vec::new();
    for entry in reference.entries.iter().filter(|e| !topics::is_hook(e)) {
        let name = entry.key.rsplit('.').next().unwrap_or(&entry.key);
        // Signs like `[]` are told in words.
        let written = match entry.sort {
            Sort::Function if !name.starts_with("__") => format!("{name}("),
            _ => name.trim_matches('_').to_string(),
        };
        let sign = name.starts_with("__");
        if !sign && !interface.contains(&written) {
            missing.push(&entry.key);
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

/// When a kit writes its functions in another way, they are no longer found, and nobody would see
/// it on the pages.
#[test]
fn most_functions_are_found_in_the_other_languages() {
    let reference = reference();
    let functions = || {
        reference
            .entries
            .iter()
            .filter(|e| e.sort == Sort::Function)
    };
    for kit in Kit::ALL {
        let found = |e: &&super::entries::Entry| e.kits.get(&kit).is_some_and(|k| !k.is_empty());
        let count = functions().filter(found).count();
        println!("{}: {count} of {}", kit.key(), functions().count());
        assert!(
            count * 5 > functions().count() * 4,
            "{}: {count}",
            kit.key()
        );
    }
}
