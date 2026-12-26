//! Files of a plugin in its own folder, and lines in the log of the server.

use cs_mod_api::LiveValue;

use super::{Answer, ask};
use crate::bridge::HostBridge;

/// What goes over at once. The file changes with the last piece.
const PIECE: usize = 3 * 1024;

/// The text of a file, `None` if there is no such file.
pub fn read(host: &mut impl HostBridge, path: &str) -> Answer<Option<String>> {
    read_with(host, "file_read", path)
}

fn read_with(host: &mut impl HostBridge, call: &str, path: &str) -> Answer<Option<String>> {
    let mut all = String::new();
    loop {
        let (from, most) = (all.len() as i64, PIECE as i32);
        let piece: Option<String> = ask(host, call, &[path.into(), from.into(), most.into()])?;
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

fn put(host: &mut impl HostBridge, path: &str, text: &str, append: bool) -> Answer<()> {
    let mut from = 0;
    loop {
        let rest = &text[from..];
        let piece = &rest[..rest.floor_char_boundary(PIECE)];
        from = put_piece(
            host,
            "file_write",
            path,
            piece.into(),
            append,
            from,
            text.len(),
        )?;
        if from == text.len() {
            return Ok(());
        }
    }
}

/// Sends the piece from the byte `from` on of a file with `len` bytes; gives where the next one
/// starts.
fn put_piece(
    host: &mut impl HostBridge,
    call: &str,
    path: &str,
    piece: LiveValue,
    append: bool,
    from: usize,
    len: usize,
) -> Answer<usize> {
    let next = from
        + match &piece {
            LiveValue::Text(text) => text.len(),
            LiveValue::Bytes(bytes) => bytes.len(),
            _ => 0,
        };
    let (start, more) = (LiveValue::Int(from as i64), next < len);
    let args = [path.into(), piece, append.into(), start, more.into()];
    ask::<()>(host, call, &args)?;
    Ok(next)
}

/// The bytes of a file, `None` if there is no such file.
pub fn read_bytes(host: &mut impl HostBridge, path: &str) -> Answer<Option<Vec<u8>>> {
    bytes_with(host, "file_bytes", path)
}

/// As [`read_bytes`], for a file of the game (permission `game_files`).
pub fn read_game_bytes(host: &mut impl HostBridge, path: &str) -> Answer<Option<Vec<u8>>> {
    bytes_with(host, "game_file_bytes", path)
}

fn bytes_with(host: &mut impl HostBridge, call: &str, path: &str) -> Answer<Option<Vec<u8>>> {
    let mut all = Vec::new();
    loop {
        let (from, most) = (all.len() as i64, PIECE as i32);
        match ask::<LiveValue>(host, call, &[path.into(), from.into(), most.into()])? {
            LiveValue::Bytes(piece) if piece.is_empty() => return Ok(Some(all)),
            LiveValue::Bytes(piece) => all.extend(piece),
            _ => return Ok(None),
        }
    }
}

/// Puts bytes in the place of what is in the file, or behind it.
pub fn write_bytes(
    host: &mut impl HostBridge,
    path: &str,
    bytes: &[u8],
    append: bool,
) -> Answer<()> {
    let mut from = 0;
    loop {
        let piece = &bytes[from..bytes.len().min(from + PIECE)];
        let piece = LiveValue::Bytes(piece.to_vec());
        from = put_piece(
            host,
            "file_put_bytes",
            path,
            piece,
            append,
            from,
            bytes.len(),
        )?;
        if from == bytes.len() {
            return Ok(());
        }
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
    info_with(host, "file_info", path)
}

fn info_with(host: &mut impl HostBridge, call: &str, path: &str) -> Answer<Option<(u64, i64)>> {
    let info: Option<Vec<i64>> = ask(host, call, &[path.into()])?;
    Ok(info.and_then(|i| Some((u64::try_from(*i.first()?).ok()?, *i.get(1)?))))
}

/// The text of a file of the game, like `maps/de_dust2.txt` (permission `game_files`). Maps, lists,
/// sprites, `.ini` and `.txt` can be read; configuration, logs and what may hold passwords cannot.
pub fn read_game(host: &mut impl HostBridge, path: &str) -> Answer<Option<String>> {
    read_with(host, "game_file_read", path)
}

/// The names in a folder of the game that can be read, those of folders with a `/` behind.
pub fn list_game(host: &mut impl HostBridge, folder: &str) -> Answer<Option<Vec<String>>> {
    ask(host, "game_file_list", &[folder.into()])
}

/// The bytes of a file of the game and when it was written, in seconds since 1970.
pub fn game_info(host: &mut impl HostBridge, path: &str) -> Answer<Option<(u64, i64)>> {
    info_with(host, "game_file_info", path)
}

/// A line in the log of the server, with its date and time.
pub fn log_event(host: &mut impl HostBridge, line: &str) -> Answer<()> {
    ask(host, "log_event", &[LiveValue::from(line)])
}

/// The hash of a text of at most 4000 bytes in hexadecimal digits. The kinds are `crc32`, `md5`,
/// `sha1`, `sha256`, `sha3_224` to `sha3_512` and `keccak_224` to `keccak_512`.
pub fn hash(host: &mut impl HostBridge, text: &str, kind: &str) -> Answer<String> {
    ask(host, "hash_text", &[text.into(), kind.into()])
}

/// The hash of a file in the folder of the plugin; `None` if there is no such file.
pub fn hash_file(host: &mut impl HostBridge, path: &str, kind: &str) -> Answer<Option<String>> {
    ask(host, "hash_file", &[path.into(), kind.into()])
}

/// The hash of a file of the game (permission `game_files`) of at most 64 MB.
pub fn hash_game(host: &mut impl HostBridge, path: &str, kind: &str) -> Answer<Option<String>> {
    ask(host, "hash_game_file", &[path.into(), kind.into()])
}
