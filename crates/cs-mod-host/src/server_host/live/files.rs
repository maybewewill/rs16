//! Files of a plugin and what the clients download, and lines in the log of the server.

use super::*;
use crate::game_files;
use crate::plugin_files::{Piece, PluginFiles};

/// What a call pays that only looks for a file, and one that changes something on the disk: as for
/// so many KB.
const LOOK: u64 = 16;
const CHANGE: u64 = 128;

pub(super) const FUNCTIONS: &[Function] = &[
    ("file_read", Permission::Files, Live, |c| c.file_read()),
    ("file_write", Permission::Files, Live, |c| c.file_write()),
    ("file_bytes", Permission::Files, Live, |c| {
        c.files(|c, id, files| {
            let (from, most) = (c.bytes(1)?.unwrap_or(0), c.bytes(2)?);
            c.read_bytes(files.read_raw(id, &c.text(0)?, from, most))
        })
    }),
    ("file_put_bytes", Permission::Files, Live, |c| {
        let LiveValue::Bytes(bytes) = c.arg(1) else {
            return Err(c.wrong(1, "bytes"));
        };
        c.file_put(bytes)
    }),
    ("file_delete", Permission::Files, Live, |c| {
        c.worked(CHANGE);
        c.files(|c, id, files| done(files.delete(id, &c.text(0)?)))
    }),
    ("file_rename", Permission::Files, Live, |c| {
        c.worked(CHANGE);
        c.files(|c, id, files| done(files.rename(id, &c.text(0)?, &c.text(1)?)))
    }),
    ("file_list", Permission::Files, Live, |c| c.file_list()),
    ("file_info", Permission::Files, Live, |c| c.file_info()),
    ("game_file_read", Permission::GameFiles, Live, |c| {
        let (path, from, most) = (c.text(0)?, c.bytes(1)?.unwrap_or(0), c.bytes(2)?);
        let dirs = c.game_dirs()?;
        // Room for any one letter.
        let most = most.map(|n| n.max(4));
        c.read_text(game_files::read(&dirs, &path, from, most, &c.passwords()))
    }),
    ("game_file_bytes", Permission::GameFiles, Live, |c| {
        let (path, from, most) = (c.text(0)?, c.bytes(1)?.unwrap_or(0), c.bytes(2)?);
        let (dirs, limit) = (c.game_dirs()?, crate::plugin_files::MAX_READ);
        let bytes = game_files::read_raw(&dirs, &path, from, most, limit, &c.passwords());
        c.read_bytes(bytes)
    }),
    ("game_file_list", Permission::GameFiles, Live, |c| {
        c.game_names()
    }),
    ("game_file_info", Permission::GameFiles, Live, |c| {
        let path = c.text(0)?;
        c.worked(LOOK);
        info_or_none(game_files::info(&c.game_dirs()?, &path))
    }),
    ("log_event", Permission::Files, Live, |c| {
        let line = c.text(0)?;
        c.eng.log_print_unwatched(&line);
        Ok(LiveValue::None)
    }),
];

/// The folder of the game that a plugin asked for last.
pub(super) struct Listed {
    mod_id: String,
    path: String,
    names: Vec<String>,
}

fn done(result: Result<bool, String>) -> Answer {
    result.map(LiveValue::from).map_err(LiveError::value)
}

fn info_or_none(info: Result<Option<(u64, i64)>, String>) -> Answer {
    let info = info.map_err(LiveError::value)?;
    Ok(info.map_or(LiveValue::None, |(bytes, at)| {
        LiveValue::List(vec![LiveValue::Int(bytes as i64), LiveValue::Int(at)])
    }))
}

impl Call<'_, '_> {
    /// Work with files, as much as for so many KB.
    fn worked(&self, kb: u64) {
        self.work.set(self.work.get() + kb);
    }

    /// Bytes that were read, written or hashed.
    pub(super) fn worked_on(&self, bytes: usize) {
        self.worked(LOOK + bytes as u64 / 1024);
    }

    fn read_text(&self, text: Result<Option<String>, String>) -> Answer {
        let text = text.map_err(LiveError::value)?;
        self.worked_on(text.as_ref().map_or(0, String::len));
        Ok(text.map_or(LiveValue::None, LiveValue::Text))
    }

    fn read_bytes(&self, bytes: Result<Option<Vec<u8>>, String>) -> Answer {
        let bytes = bytes.map_err(LiveError::value)?;
        self.worked_on(bytes.as_ref().map_or(0, Vec::len));
        Ok(bytes.map_or(LiveValue::None, LiveValue::Bytes))
    }

    /// The names from the one with the number in argument `at` on, as many as go into the bytes of
    /// the next argument.
    fn read_names(&self, names: &[String], at: usize) -> Answer {
        /// What goes over with a text, and more.
        const HEAD: u64 = 8;
        let from = usize::try_from(self.bytes(at)?.unwrap_or(0)).unwrap_or(usize::MAX);
        let mut room = self.bytes(at + 1)?.unwrap_or(u64::MAX);
        let mut fits = |name: &str| {
            let left = room.checked_sub(name.len() as u64 + HEAD);
            room = left.unwrap_or(0);
            left.is_some()
        };
        let names = names.iter().skip(from).take_while(|name| fits(name));
        Ok(LiveValue::List(
            names.cloned().map(LiveValue::Text).collect(),
        ))
    }

    /// The names in a folder of the game. The folder is read and paid for with the first page; the
    /// next ones go on in what was read then.
    fn game_names(&self) -> Answer {
        let path = self.folder(0)?;
        let next = self.bytes(1)?.is_some_and(|from| from > 0);
        let last = self.classes(|c| c.listed.take());
        let of_it = |l: &Listed| next && l.mod_id == self.mod_id && l.path == path;
        let listed = match last.filter(of_it) {
            Some(listed) => {
                self.worked(LOOK);
                listed
            }
            None => {
                let names = game_files::list(&self.game_dirs()?, &path);
                let names = names.map_err(LiveError::value)?;
                self.worked(LOOK + names.as_ref().map_or(0, Vec::len) as u64);
                let Some(names) = names else {
                    return Ok(LiveValue::None);
                };
                let mod_id = self.mod_id.to_string();
                Listed {
                    mod_id,
                    path,
                    names,
                }
            }
        };
        let page = self.read_names(&listed.names, 1);
        self.classes(|c| c.listed = Some(listed));
        page
    }

    /// Knows the cvars that hold a password.
    pub(super) fn passwords(&self) -> impl Fn(&str) -> bool {
        move |name: &str| PluginCvars::protected(self.eng, name)
    }

    /// The folders of the game, the first one first.
    pub(super) fn game_dirs(&self) -> Result<Vec<PathBuf>, LiveError> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        match core.game_dirs.is_empty() {
            true => Err(LiveError::value("there is no folder of the game here")),
            false => Ok(core.game_dirs.clone()),
        }
    }

    /// The path of a folder, empty when it is left out.
    fn folder(&self, at: usize) -> Result<String, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(String::new()),
            _ => self.text(at),
        }
    }

    fn files(&self, act: impl FnOnce(&Self, &str, &mut PluginFiles) -> Answer) -> Answer {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        act(self, self.mod_id, &mut core.files)
    }

    /// A number of bytes, `None` when it is not given.
    fn bytes(&self, at: usize) -> Result<Option<u64>, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(None),
            _ => u64::try_from(self.int(at)?)
                .map(Some)
                .map_err(|_| self.wrong(at, "0 or more")),
        }
    }

    /// `file_read(path, from, most)`: the text from the byte `from` on, at most `most` bytes, up to
    /// the end of a letter.
    fn file_read(&mut self) -> Answer {
        self.files(|c, id, files| {
            let (from, most) = (c.bytes(1)?.unwrap_or(0), c.bytes(2)?);
            // Room for any one letter.
            c.read_text(files.read(id, &c.text(0)?, from, most.map(|n| n.max(4))))
        })
    }

    /// `file_write(path, text, append, from, more)`. A module sends a long text in pieces: `from`
    /// is what it has sent before, `more` that this is not the last one. The file changes with the
    /// last one. Without `from` the text is all there is.
    fn file_write(&mut self) -> Answer {
        let LiveValue::Text(text) = self.arg(1) else {
            return Err(self.wrong(1, "a text"));
        };
        self.file_put(text.as_bytes())
    }

    fn file_put(&self, bytes: &[u8]) -> Answer {
        let yes = |at| !matches!(self.arg(at), LiveValue::None | LiveValue::Int(0));
        let (append, last) = (yes(2), !yes(4));
        let from = self.bytes(3)?.unwrap_or(0);
        self.worked_on(bytes.len());
        if last {
            self.worked(CHANGE + from / 1024);
        }
        self.files(|c, id, files| {
            let piece = Piece { from, last };
            let written = files.write_piece(id, &c.text(0)?, bytes, append, piece);
            written.map_err(LiveError::value)?;
            Ok(LiveValue::None)
        })
    }

    /// `file_list(folder)`: without a folder the plugin's own.
    fn file_list(&mut self) -> Answer {
        self.files(|c, id, files| {
            let names = files.list(id, &c.folder(0)?).map_err(LiveError::value)?;
            c.worked(LOOK + names.as_ref().map_or(0, Vec::len) as u64);
            names.map_or(Ok(LiveValue::None), |names| c.read_names(&names, 1))
        })
    }

    /// `file_info(path)`: its bytes, and when it was written.
    fn file_info(&mut self) -> Answer {
        self.worked(LOOK);
        self.files(|c, id, files| info_or_none(files.info(id, &c.text(0)?)))
    }
}
