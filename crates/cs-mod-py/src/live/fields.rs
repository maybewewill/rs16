//! What a hook is about, field by field.

use super::*;

/// `e.fields` in the hooks that have it.
const FIELDS: Class = Class {
    name: "Fields",
    attrs: Some(("field_get", "field_set")),
    ..Class::EMPTY
};

pub(super) const TOPIC: Topic = Topic {
    classes: &[FIELDS],
    ..Topic::EMPTY
};

pub(crate) fn fields(vm: &mut PyVm) -> Result<PyVal, PyError> {
    made::object(vm, FIELDS.name, LiveValue::None)
}
