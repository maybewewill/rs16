//! The named places of the map, which `/edit` makes: `mod.places("shop")`.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method("places", "place_list", &["name?", "kind?"], places),
        Method("place", "place_get", &["id"], one_place),
        Method(
            "places_near",
            "place_near",
            &["point", "count?", "radius?", "name?", "kind?"],
            places,
        ),
        Method("place_in_view", "place_in_view", &["player"], one_place),
        Method(
            "add_place",
            "place_add",
            &["kind", "name", "at", "to?", "yaw?", "what?"],
            from_live,
        ),
        Method(
            "change_place",
            "place_change",
            &["id", "kind", "name", "at", "to?", "yaw?", "what?"],
            from_live,
        ),
        Method("note_place", "place_note", &["id", "note"], from_live),
        Method("remove_place", "place_remove", &["id"], yes_no),
        Method("save_places", "place_save", &[], from_live),
        Method("unsaved_places", "place_unsaved", &[], yes_no),
        Method("places_revision", "place_revision", &[], from_live),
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
        all.push(one_place(vm, row)?);
    }
    Ok(PyVal::Handle(vm.alloc(HeapObj::List(all))?))
}

fn one_place(vm: &mut PyVm, row: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::List(row) = row else {
        return from_live(vm, row);
    };
    let Ok([id, kind, name, a, b, yaw, what, note]) = <[LiveValue; 8]>::try_from(row) else {
        return Ok(PyVal::None);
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
    Ok(PyVal::Handle(id))
}
