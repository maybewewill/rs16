//! What tools for plugin authors look up: textures, who made an entity, how long plugins take.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method(
            "trace_texture",
            "trace_texture",
            &["start", "end", "entity?"],
            from_live,
        ),
        Method("call_times", "call_times", &[], call_times),
    ],
    entity: &[Method("maker", "ent_maker", &[], from_live)],
    ..Topic::EMPTY
};

fn call_times(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::List(rows) = value else {
        return Ok(PyVal::None);
    };
    let mut all = Vec::with_capacity(rows.len());
    for row in rows {
        let LiveValue::List(row) = row else { continue };
        let names = ["plugin", "what", "calls", "ms", "worst"];
        let mut attrs = BTreeMap::new();
        for (name, value) in names.into_iter().zip(row) {
            attrs.insert(name.to_string(), from_live(vm, value)?);
        }
        let name = "CallTime".to_string();
        let id = vm.alloc(HeapObj::Native(NativeObjKind::Module { name, attrs }))?;
        all.push(PyVal::Handle(id));
    }
    Ok(PyVal::Handle(vm.alloc(HeapObj::List(all))?))
}
