//! Entities and traces. The fields of entities are attributes, see `get_entity_attr`.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method(
            "entities_in_sphere",
            "ents_in_sphere",
            &["origin", "radius", "classname"],
            from_live,
        ),
        Method("set_entities", "ents_set", &["fields", "rows"], from_live),
        Method(
            "trace_line",
            "trace_line",
            &["start", "end", "ignore", "skip"],
            trace_result,
        ),
        Method(
            "trace_hull",
            "trace_hull",
            &["start", "end", "hull", "ignore", "skip"],
            trace_result,
        ),
        Method(
            "trace_lines",
            "trace_lines",
            &["lines", "ignore", "skip"],
            trace_results,
        ),
        Method("contents_at", "contents_at", &["places"], from_live),
        Method(
            "redirect_bullet",
            "redirect_bullet",
            &["start", "direction"],
            from_live,
        ),
    ],
    entity: &[
        Method("spawn", "ent_spawn", &[], yes_no),
        Method("tie", "ent_tie", &[], from_live),
        Method("goes_back", "ent_goes_back", &[], from_live),
        Method("key_value", "ent_key_value", &["key", "value"], from_live),
        Method("set_size", "ent_set_size", &["mins", "maxs"], from_live),
    ],
    ..Topic::EMPTY
};

fn trace_results(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::List(all) = value else {
        return Ok(PyVal::None);
    };
    let traces = all.into_iter().map(|one| trace_result(vm, one));
    let traces = traces.collect::<Result<Vec<_>, _>>()?;
    Ok(PyVal::Handle(vm.alloc(HeapObj::List(traces))?))
}

/// The object a trace gives back.
fn trace_result(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::List(all) = value else {
        return Ok(PyVal::None);
    };
    let names = [
        "fraction",
        "end",
        "normal",
        "entity",
        "hitgroup",
        "all_solid",
        "start_solid",
    ];
    let mut attrs = BTreeMap::new();
    for (name, value) in names.into_iter().zip(all) {
        let value = match value {
            LiveValue::Int(x) if name.ends_with("solid") => PyVal::Bool(x != 0),
            value => from_live(vm, value)?,
        };
        attrs.insert(name.to_string(), value);
    }
    let name = "Trace".to_string();
    let id = vm.alloc(HeapObj::Native(NativeObjKind::Module { name, attrs }))?;
    Ok(PyVal::Handle(id))
}
