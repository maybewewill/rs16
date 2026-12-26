//! Files of a plugin in its own folder, and lines in the log of the server.

use cs_mod_api::LiveValue;

use super::{Answer, ask};
use crate::bridge::HostBridge;

/// What goes over at once.
const PIECE: usize = 3 * 1024;

/// The text of a file, `None` if there is no such file.
pub fn read(host: &mut impl HostBridge, path: &str) -> Answer<Option<String>> {
    let mut all = String::new();
    loop {
        let (from, most) = (all.len() as i64, PIECE as i32);
        let piece: Option<String> =
            ask(host, "file_read", &[path.into(), from.into(), most.into()])?;
        match piece {
            None => return Ok(None),
            Some(piece) if piece.is_empty() => return Ok(Some(all)),
            Some(piece) => all.push_str(&piece),
        }
    }
}

/// Puts `text` in the place of what is in the file. Makes the folders of the path.
pub fn write(host: &mut impl HostBridge, path: &str, text: &str) -> Answer<()> {
    put(host, path, text, false)
}

/// Puts `text` behind what is in the file.
pub fn append(host: &mut impl HostBridge, path: &str, text: &str) -> Answer<()> {
    put(host, path, text, true)
}

fn put(host: &mut impl HostBridge, path: &str, text: &str, mut append: bool) -> Answer<()> {
    let mut rest = text;
    loop {
        let (piece, more) = rest.split_at(rest.floor_char_boundary(PIECE));
        ask::<()>(
            host,
            "file_write",
            &[path.into(), piece.into(), append.into()],
        )?;
        if more.is_empty() {
            return Ok(());
        }
        (rest, append) = (more, true);
    }
}

/// Deletes a file or an empty folder. False if it was not there.
pub fn delete(host: &mut impl HostBridge, path: &str) -> Answer<bool> {
    ask(host, "file_delete", &[path.into()])
}

/// Gives a file another name, in the place of a file that has it. False if it was not there.
pub fn rename(host: &mut impl HostBridge, path: &str, to: &str) -> Answer<bool> {
    ask(host, "file_rename", &[path.into(), to.into()])
}

/// The names in a folder in their order, those of folders with a `/` behind; `None` without such a
/// folder. An empty `folder` is the one of the plugin.
pub fn list(host: &mut impl HostBridge, folder: &str) -> Answer<Option<Vec<String>>> {
    ask(host, "file_list", &[folder.into()])
}

/// The bytes of a file and when it was written, in seconds since 1970.
pub fn info(host: &mut impl HostBridge, path: &str) -> Answer<Option<(u64, i64)>> {
    let info: Option<Vec<i64>> = ask(host, "file_info", &[path.into()])?;
    Ok(info.and_then(|i| Some((u64::try_from(*i.first()?).ok()?, *i.get(1)?))))
}

/// A line in the log of the server, with its date and time.
pub fn log_event(host: &mut impl HostBridge, line: &str) -> Answer<()> {
    ask(host, "log_event", &[LiveValue::from(line)])
}
