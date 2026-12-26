//! Hashes of texts and files, the same ones as for AMX Mod X plugins.

use cs_amxx::{HASHES, hash_by_name};

use super::*;
use crate::game_files;

/// The largest file of the game that is hashed: maps are large.
const MAX_GAME_FILE: u64 = 64 << 20;

/// What every plugin may ask without a permission.
pub(super) const READS: &[Function] = &[("hash_text", Permission::Storage, Live, |c| {
    let LiveValue::Text(text) = c.arg(0) else {
        return Err(c.wrong(0, "a text"));
    };
    c.hash(Some(text.as_bytes()))
})];

pub(super) fn is_read(name: &str) -> bool {
    READS.iter().any(|f| f.0 == name)
}

pub(super) const FUNCTIONS: &[Function] = &[
    ("hash_file", Permission::Files, Live, |c| {
        let path = c.text(0)?;
        let bytes = {
            let core = c.core.lock().unwrap_or_else(|e| e.into_inner());
            core.files.read_raw(c.mod_id, &path, 0, None)
        };
        c.hash(bytes.map_err(LiveError::value)?.as_deref())
    }),
    ("hash_game_file", Permission::GameFiles, Live, |c| {
        let (path, dirs) = (c.text(0)?, c.game_dirs()?);
        let bytes = game_files::read_raw(&dirs, &path, 0, None, MAX_GAME_FILE, &c.passwords());
        c.hash(bytes.map_err(LiveError::value)?.as_deref())
    }),
];

impl Call<'_, '_> {
    /// The hash that argument 1 names, `sha256` without it; nothing for a file that is not there.
    fn hash(&self, bytes: Option<&[u8]>) -> Answer {
        let name = match self.arg(1) {
            LiveValue::None => "sha256".to_string(),
            _ => self.text(1)?,
        };
        if !HASHES.contains(&name.as_str()) {
            let why = format!("there is no hash `{name}`, but {}", HASHES.join(", "));
            return Err(LiveError::value(why));
        }
        // It is read and hashed.
        self.worked_on(2 * bytes.map_or(0, <[u8]>::len));
        let text = bytes.and_then(|bytes| hash_by_name(&name, bytes));
        Ok(text.map_or(LiveValue::None, LiveValue::Text))
    }
}
