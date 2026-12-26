//! The named places of the map, which `/edit` makes: `mod.places("shop")`.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method("places", "place_list", &["name", "kind"], places),
        Method(
            "add_place",
            "place_add",
            &["kind", "name", "at", "to", "yaw", "what"],
            from_live,
        ),
        Method(
            "change_place",
            "place_change",
            &["id", "kind", "name", "at", "to", "yaw", "what"],
            from_live,
        ),
        Method("note_place", "place_note", &["id", "note"], from_live),
        Method("remove_place", "place_remove", &["id"], yes_no),
        Method("save_places", "place_save", &[], from_live),
        Method("unsaved_places", "place_unsaved", &[], yes_no),
    ],
    ..Topic::EMPTY
};

/// One object for each place, with what its kind has.
fn places(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::List(rows) = value else {
        return from_live(vm, value);
    };
    let mut all = Vec::with_capacity(rows.len());
    for row in rows {
        let LiveValue::List(row) = row else { continue };
        let Ok([id, kind, name, a, b, yaw, what, note]) = <[LiveValue; 8]>::try_from(row) else {
            continue;
        };
        let fields = match &kind {
            LiveValue::Text(kind) if kind == "box" => vec![("min", a), ("max", b)],
            LiveValue::Text(kind) if kind == "spawn" => {
                vec![("at", a), ("yaw", yaw), ("team", what)]
            }
            LiveValue::Text(kind) if kind == "model" => {
                vec![("at", a), ("yaw", yaw), ("model", what)]
            }
            _ => vec![("at", a), ("yaw", yaw)],
        };
        let mut attrs = BTreeMap::new();
        let all_have = [("id", id), ("kind", kind), ("name", name), ("note", note)];
        for (key, value) in all_have.into_iter().chain(fields) {
            attrs.insert(key.to_string(), from_live(vm, value)?);
        }
        let name = "Place".to_string();
        let id = vm.alloc(HeapObj::Native(NativeObjKind::Module { name, attrs }))?;
        all.push(PyVal::Handle(id));
    }
    Ok(PyVal::Handle(vm.alloc(HeapObj::List(all))?))
}
