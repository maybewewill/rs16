//! What the reference describes: every class, function and field of the stub under its public name,
//! with the permission it needs and how the other languages write it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::calls::Calls;
use super::docstring::Doc;
use super::sdk::{self, Kit, SdkFn};
use super::stub::{Class, Kind, Member, Signature, Stub};

/// One thing with an entry of its own.
#[derive(Debug)]
pub struct Entry {
    /// `Mod.read_file`, `Zone.add_round`, `Zone`: the class that a script knows, and the member.
    pub key: String,
    /// The class of the stub it stands in: `_ModFiles`.
    pub part: String,
    /// `mod.read_file`
    pub title: String,
    /// The place on its page: `mod-read_file`.
    pub id: String,
    pub sort: Sort,
    pub doc: Doc,
    /// One for each overload; for a field `player.health: int`.
    pub python: Vec<String>,
    /// The names of the parameters with their type and default value.
    pub params: Vec<(String, String, String)>,
    /// The type of a field, or what a function gives back.
    pub ty: String,
    /// The value of a constant.
    pub value: Option<String>,
    pub permission: Option<String>,
    /// The permission is only for setting it.
    pub only_to_write: bool,
    /// It can be called while the plugin is loaded.
    pub at_load: bool,
    /// How the other languages write it; without a language nothing is known about it.
    pub kits: BTreeMap<Kit, Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Class,
    Function,
    Field,
    Constant,
}

/// The class of the stub that a script knows: `_ModFiles` is a part of `mod`.
pub fn public_class(name: &str) -> Option<&str> {
    match name {
        _ if name.starts_with("_Mod") => Some("Mod"),
        _ if name.starts_with("_Player") => Some("Player"),
        // Only the type of a field.
        _ if name.starts_with('_') => None,
        name => Some(name),
    }
}

/// What stands before the point in a script.
fn object(class: &str) -> &str {
    match class {
        "Mod" => "mod",
        "Vfx" => "vfx",
        "Storage" => "mod.storage",
        "Leaderboard" => "mod.leaderboard",
        "Round" => "mod.round",
        "Player" => "player",
        "Entity" => "entity",
        "Event" => "ev",
        "Fields" => "ev.fields",
        "Test" => "t",
        class => class,
    }
}

/// What the stub alone says, in its order.
pub fn from_stub(stub: &Stub) -> Vec<Entry> {
    let mut all = Vec::new();
    for class in &stub.classes {
        let Some(public) = public_class(&class.name) else {
            continue;
        };
        if public == class.name {
            all.push(class_entry(class));
        }
        for member in &class.members {
            if member.name != "__init__" {
                all.push(member_entry(public, class, member));
            }
        }
    }
    all
}

/// All entries in the order of the stub, with permissions and the other languages.
pub fn read(root: &Path, stub: &Stub) -> Result<Vec<Entry>, String> {
    let calls = Calls::read(root)?;
    let mut kits = BTreeMap::new();
    for kit in Kit::ALL {
        kits.insert(kit, sdk::read(root, kit)?);
    }
    let mut all = from_stub(stub);
    for entry in &mut all {
        entry.permission = calls.permission(&entry.key);
        entry.only_to_write = entry.sort == Sort::Field && calls.only_to_write(&entry.key);
        if let Some(functions) = calls.of.get(&entry.key) {
            entry.at_load = !functions.is_empty()
                && functions
                    .iter()
                    .all(|f| calls.live.get(f).is_some_and(|l| l.at_load));
            for (kit, sdk) in &kits {
                let mut found = same_function(entry, functions, *kit, sdk);
                if *kit == Kit::Rust {
                    let attributes = functions.iter().filter(|f| f.starts_with("#["));
                    found.extend(attributes.map(|a| format!("{a}\nfn my_function()")));
                }
                entry.kits.insert(*kit, found);
            }
        }
    }
    Ok(all)
}

/// A class with its constructor.
fn class_entry(class: &Class) -> Entry {
    let mut doc = class.doc.clone();
    let new = class.member("__init__");
    let mut python = Vec::new();
    let mut params = Vec::new();
    if let Some(Member {
        doc: more,
        kind: Kind::Function(signatures),
        ..
    }) = new
    {
        python.extend(signatures.iter().map(|s| call_line(&class.name, s, false)));
        params = parameters(signatures);
        add(&mut doc, more);
    }
    Entry {
        title: object(&class.name).to_string(),
        id: place(&class.name, None),
        key: class.name.clone(),
        part: class.name.clone(),
        sort: Sort::Class,
        doc,
        python,
        params,
        ty: String::new(),
        value: None,
        permission: None,
        only_to_write: false,
        at_load: false,
        kits: BTreeMap::new(),
    }
}

/// What the docstring of `__init__` says belongs to the class.
fn add(doc: &mut Doc, more: &Doc) {
    let new = |text: &&String| !doc.text.contains(text);
    let text: Vec<_> = more.text.iter().filter(new).cloned().collect();
    doc.text.extend(text);
    doc.args.extend(more.args.iter().cloned());
    doc.notes.extend(more.notes.iter().cloned());
    doc.amxx.extend(more.amxx.iter().cloned());
    for (to, from) in [
        (&mut doc.returns, &more.returns),
        (&mut doc.example, &more.example),
        (&mut doc.permission, &more.permission),
    ] {
        if to.is_empty() {
            to.clone_from(from);
        }
    }
}

fn member_entry(public: &str, class: &Class, member: &Member) -> Entry {
    let object = object(public);
    let constants = class.members.iter().all(is_constant);
    let title = title(object, &member.name);
    let (sort, python, params, ty, value) = match &member.kind {
        Kind::Field { ty, value } => {
            let sort = if constants {
                Sort::Constant
            } else {
                Sort::Field
            };
            let ty = readable(ty);
            let line = sdk::wrap(&format!("{title}: {ty}"));
            (sort, vec![line], Vec::new(), ty, value.clone())
        }
        Kind::Function(signatures) => {
            let lines = signatures.iter().map(|s| match member.name.as_str() {
                name if name.starts_with("__") => format!("{title}{}", returns(s)),
                _ => call_line(&title, s, true),
            });
            let ty = readable(&signatures[0].returns);
            let params = parameters(signatures);
            (Sort::Function, lines.collect(), params, ty, None)
        }
    };
    Entry {
        key: format!("{public}.{}", member.name),
        part: class.name.clone(),
        id: place(public, Some(&member.name)),
        title,
        sort,
        doc: member.doc.clone(),
        python,
        params,
        ty,
        value,
        permission: None,
        only_to_write: false,
        at_load: false,
        kits: BTreeMap::new(),
    }
}

fn is_constant(member: &Member) -> bool {
    matches!(member.kind, Kind::Field { value: Some(_), .. })
}

/// How a script writes it: the methods with `__` stand for signs.
fn title(object: &str, name: &str) -> String {
    match name {
        "__getitem__" if object == "PlayerData" => "PlayerData[player]".into(),
        "__getitem__" => format!("{object}[key]"),
        "__setitem__" => format!("{object}[key] = value"),
        "__delitem__" => format!("del {object}[key]"),
        "__contains__" => format!("key in {object}"),
        "__len__" => format!("len({object})"),
        "__getattr__" => format!("{object}.NAME"),
        "__setattr__" => format!("{object}.NAME = value"),
        name => format!("{object}.{name}"),
    }
}

/// `mod-read_file`, `zone-add_round`, `zone`
fn place(class: &str, member: Option<&str>) -> String {
    let class = class.to_ascii_lowercase();
    match member {
        Some(member) => format!("{class}-{}", member.trim_matches('_')),
        None => class,
    }
}

/// `player.damage(amount: float, bits: int = 0) -> None`
fn call_line(title: &str, signature: &Signature, with_answer: bool) -> String {
    let params = signature.params.iter().map(|p| {
        let mut out = p.name.clone();
        if !p.ty.is_empty() {
            out = format!("{out}: {}", readable(&p.ty));
        }
        if !p.default.is_empty() {
            let sign = if p.ty.is_empty() { "=" } else { " = " };
            out = format!("{out}{sign}{}", p.default);
        }
        out
    });
    let params: Vec<_> = params.collect();
    let answer = if with_answer {
        returns(signature)
    } else {
        String::new()
    };
    sdk::wrap(&format!("{title}({}){answer}", params.join(", ")))
}

fn returns(signature: &Signature) -> String {
    format!(" -> {}", readable(&signature.returns))
}

fn parameters(signatures: &[Signature]) -> Vec<(String, String, String)> {
    let mut all: Vec<(String, String, String)> = Vec::new();
    for param in signatures.iter().flat_map(|s| &s.params) {
        let name = param.bare();
        if !name.is_empty() && !all.iter().any(|p| p.0 == name) {
            all.push((name.into(), readable(&param.ty), param.default.clone()));
        }
    }
    all
}

/// `Optional[Union[Entity, int]]` is `Entity | int | None`; a decorator gives back a function.
pub fn readable(ty: &str) -> String {
    let ty = ty.trim();
    if ty == "_F" {
        return "function".into();
    }
    let Some((head, rest)) = ty.split_once('[') else {
        return ty.to_string();
    };
    let Some(end) = super::stub::closing(rest).filter(|end| end + 1 == rest.len()) else {
        return ty.to_string();
    };
    let mut parts: Vec<String> = Vec::new();
    for part in super::stub::split_top(&rest[..end], ',') {
        for part in readable(part).split(" | ") {
            // `A | None` once, with `None` at the end.
            let part = part.to_string();
            if !matches!(head, "Optional" | "Union") || !parts.contains(&part) {
                parts.push(part);
            }
        }
    }
    match head {
        "Optional" | "Union" => {
            let none = parts.iter().any(|p| p == "None") || head == "Optional";
            parts.retain(|p| p != "None");
            if none {
                parts.push("None".into());
            }
            parts.join(" | ")
        }
        "Callable" => "function".into(),
        _ => {
            let inside = super::stub::split_top(&rest[..end], ',');
            let inside: Vec<_> = inside.into_iter().map(readable).collect();
            let head = match head {
                "Tuple" => "tuple",
                "List" => "list",
                head => head,
            };
            format!("{head}[{}]", inside.join(", "))
        }
    }
}

/// The functions of a kit that do the same: they call the same function of the server. Of several
/// the ones with the same name, and of these the ones of the same type.
fn same_function(
    entry: &Entry,
    functions: &BTreeSet<String>,
    kit: Kit,
    sdk: &[SdkFn],
) -> Vec<String> {
    let (owner, name) = entry.key.split_once('.').unwrap_or((&entry.key, "new"));
    let name = plain(name);
    let mut found: Vec<(i32, &SdkFn)> = Vec::new();
    for f in sdk {
        let calls = |c: &String| {
            f.calls.contains(c) || c.strip_prefix("sdk:") == Some(&written(f)) || vfx(c, f)
        };
        if !functions.iter().any(calls) {
            continue;
        }
        let other = plain(&f.name);
        let same_name = other == name || other == format!("set{name}") || entry.sort == Sort::Class;
        let same_owner = plain(&f.owner) == plain(owner) || (owner == "Mod" && f.owner.is_empty());
        let raw = f.name.starts_with("cs16_") || f.owner == "HostBridge";
        let score = i32::from(same_name) * 4 + i32::from(same_owner) * 2 - i32::from(raw) * 5;
        found.push((score, f));
    }
    let best = found.iter().map(|f| f.0).max().unwrap_or(0);
    let mut lines: Vec<String> = Vec::new();
    for (_, f) in found.iter().filter(|f| f.0 == best) {
        let line = f.shown(kit);
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    lines.truncate(6);
    lines
}

fn vfx(call: &str, f: &SdkFn) -> bool {
    let Some(name) = call.strip_prefix("vfx_") else {
        return false;
    };
    f.calls.iter().any(|c| {
        c.strip_prefix("VfxOp::")
            .is_some_and(|op| plain(op) == plain(name))
    })
}

fn written(f: &SdkFn) -> String {
    match f.owner.as_str() {
        "" => f.name.clone(),
        owner => format!("{owner}.{}", f.name),
    }
}

/// Go and Python write names differently: `AddRound` and `add_round`.
fn plain(name: &str) -> String {
    let letters = name.chars().filter(|c| *c != '_');
    letters.map(|c| c.to_ascii_lowercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_are_written_as_people_read_them() {
        for (ty, good) in [
            (
                "Optional[Union[Entity, Player, int]]",
                "Entity | Player | int | None",
            ),
            (
                "Union[Player, Sequence[Player], Vec3, None]",
                "Player | Sequence[Player] | Vec3 | None",
            ),
            ("Optional[Tuple[Vec3, Vec3]]", "tuple[Vec3, Vec3] | None"),
            ("Callable[[_F], _F]", "function"),
            ("list[Union[int, str]]", "list[int | str]"),
            ("dict[str, Any]", "dict[str, Any]"),
            ("int", "int"),
        ] {
            assert_eq!(readable(ty), good);
        }
    }

    #[test]
    fn signs_have_titles_as_in_a_script() {
        assert_eq!(title("mod.storage", "__contains__"), "key in mod.storage");
        assert_eq!(title("player", "health"), "player.health");
        assert_eq!(place("Storage", Some("__getitem__")), "storage-getitem");
        assert_eq!(place("_ModFiles", None), "_modfiles");
    }
}
