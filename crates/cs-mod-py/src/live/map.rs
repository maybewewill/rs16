//! The map: what its entities are made of, and its light.

use super::*;
use crate::value::PyKey;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method("set_map_key", "map_key_set", &["key", "value"], from_live),
        Method(
            "set_lights",
            "light_style",
            &["pattern", "style?"],
            from_live,
        ),
    ],
    ..Topic::EMPTY
};

/// Keys and values in turn, as a dict.
pub(crate) fn keys_to_dict(vm: &mut PyVm, value: LiveValue) -> Result<PyVal, PyError> {
    let LiveValue::List(all) = value else {
        return Ok(PyVal::None);
    };
    let mut texts = all.into_iter();
    let mut dict = Vec::new();
    while let (Some(key), Some(value)) = (texts.next(), texts.next()) {
        if let (LiveValue::Text(key), LiveValue::Text(value)) = (key, value) {
            dict.push((PyKey::Str(key), PyVal::Str(value)));
        }
    }
    Ok(PyVal::Handle(vm.alloc(HeapObj::Dict(dict))?))
}
