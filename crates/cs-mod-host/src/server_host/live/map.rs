//! The map: what its entities are made of, and its light.

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("map_keys", Permission::Entities, Live, |c| c.map_keys()),
    ("map_key_set", Permission::Entities, Live, |c| {
        c.map_key_set()
    }),
    ("light_style", Permission::Entities, Live, |c| {
        c.light_style()
    }),
];

/// What plugins see of an entry of the map: its keys and values in turn.
pub(in crate::server_host) fn keys_to_live(keys: &[(String, String)]) -> LiveValue {
    let texts = keys.iter().flat_map(|(key, value)| [key, value]);
    LiveValue::List(texts.map(|text| text.as_str().into()).collect())
}

fn no_entry() -> LiveError {
    LiveError::Now("only in the hook `map_key_values`".to_string())
}

impl Call<'_, '_> {
    /// `map_keys()`: the keys of the entry the hook is about, with what was changed so far.
    fn map_keys(&mut self) -> Answer {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let keys = core.map_keys.as_deref();
        keys.map(keys_to_live).ok_or_else(no_entry)
    }

    /// `map_key_set(key, value)`: no value takes the key away.
    fn map_key_set(&mut self) -> Answer {
        let key = self.text(0)?;
        let value = match self.arg(1) {
            LiveValue::None => None,
            _ => Some(self.text(1)?),
        };
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let keys = core.map_keys.as_mut().ok_or_else(no_entry)?;
        if key == "classname" {
            let why = "the class stays: stop the entity in `spawn_entity` and create another one";
            return Err(LiveError::value(why));
        }
        if key.is_empty() || key.len() > MAX_KEY_BYTES {
            let why = format!("a key has 1 to {MAX_KEY_BYTES} bytes");
            return Err(LiveError::value(why));
        }
        let at = keys.iter().position(|(k, _)| *k == key);
        match (value, at) {
            (Some(value), Some(at)) => keys[at].1 = value,
            (Some(_), None) if keys.len() >= MAX_ENTITY_KEYS => {
                let why = format!("an entity has at most {MAX_ENTITY_KEYS} keys");
                return Err(LiveError::value(why));
            }
            (Some(value), None) => keys.push((key, value)),
            (None, _) => keys.retain(|(k, _)| *k != key),
        }
        Ok(LiveValue::None)
    }

    /// `light_style(pattern, style)`: no pattern gives the map its own light back.
    fn light_style(&mut self) -> Answer {
        let style = match self.arg(1) {
            LiveValue::None => 0,
            _ => u8::try_from(self.int(1)?)
                .ok()
                .filter(|style| *style < MAX_LIGHTSTYLES)
                .ok_or_else(|| self.wrong(1, "a light style from 0 to 63"))?,
        };
        if *self.arg(0) == LiveValue::None {
            self.eng.reset_light_style(style);
            return Ok(LiveValue::None);
        }
        let pattern = self.text(0)?;
        let letters = pattern.bytes().all(|c| c.is_ascii_lowercase());
        if !letters || pattern.is_empty() || pattern.len() > MAX_LIGHT_STYLE_BYTES {
            return Err(self.wrong(0, "1 to 63 letters from a, dark, to z, bright"));
        }
        self.eng.light_style(style, &pattern);
        Ok(LiveValue::None)
    }
}
