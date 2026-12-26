//! Files of a plugin and what the clients download, and lines in the log of the server.

use super::*;
use crate::game_files;
use crate::plugin_files::PluginFiles;

pub(super) const FUNCTIONS: &[Function] = &[
    ("file_read", Permission::Files, Live, |c| c.file_read()),
    ("file_write", Permission::Files, Live, |c| c.file_write()),
    ("file_bytes", Permission::Files, Live, |c| {
        c.files(|c, id, files| {
            let (from, most) = (c.bytes(1)?.unwrap_or(0), c.bytes(2)?);
            bytes_or_none(files.read_raw(id, &c.text(0)?, from, most))
        })
    }),
    ("file_put_bytes", Permission::Files, Live, |c| {
        let LiveValue::Bytes(bytes) = c.arg(1) else {
            return Err(c.wrong(1, "bytes"));
        };
        c.file_put(bytes)
    }),
    ("file_delete", Permission::Files, Live, |c| {
        c.files(|c, id, files| done(files.delete(id, &c.text(0)?)))
    }),
    ("file_rename", Permission::Files, Live, |c| {
        c.files(|c, id, files| done(files.rename(id, &c.text(0)?, &c.text(1)?)))
    }),
    ("file_list", Permission::Files, Live, |c| c.file_list()),
    ("file_info", Permission::Files, Live, |c| c.file_info()),
    ("game_file_read", Permission::GameFiles, Live, |c| {
        let (path, from, most) = (c.text(0)?, c.bytes(1)?.unwrap_or(0), c.bytes(2)?);
        let dirs = c.game_dirs()?;
        // Room for any one letter.
        text_or_none(game_files::read(&dirs, &path, from, most.map(|n| n.max(4))))
    }),
    ("game_file_bytes", Permission::GameFiles, Live, |c| {
        let (path, from, most) = (c.text(0)?, c.bytes(1)?.unwrap_or(0), c.bytes(2)?);
        let (dirs, limit) = (c.game_dirs()?, crate::plugin_files::MAX_READ);
        bytes_or_none(game_files::read_raw(&dirs, &path, from, most, limit))
    }),
    ("game_file_list", Permission::GameFiles, Live, |c| {
        let path = c.folder(0)?;
        names_or_none(game_files::list(&c.game_dirs()?, &path))
    }),
    ("game_file_info", Permission::GameFiles, Live, |c| {
        let path = c.text(0)?;
        info_or_none(game_files::info(&c.game_dirs()?, &path))
    }),
    ("log_event", Permission::Files, Live, |c| {
        let line = c.text(0)?;
        c.eng.log_print_unwatched(&line);
        Ok(LiveValue::None)
    }),
];

fn done(result: Result<bool, String>) -> Answer {
    result.map(LiveValue::from).map_err(LiveError::value)
}

fn text_or_none(text: Result<Option<String>, String>) -> Answer {
    let text = text.map_err(LiveError::value)?;
    Ok(text.map_or(LiveValue::None, LiveValue::Text))
}

fn bytes_or_none(bytes: Result<Option<Vec<u8>>, String>) -> Answer {
    let bytes = bytes.map_err(LiveError::value)?;
    Ok(bytes.map_or(LiveValue::None, LiveValue::Bytes))
}

fn names_or_none(names: Result<Option<Vec<String>>, String>) -> Answer {
    let list = |names: Vec<String>| names.into_iter().map(LiveValue::Text).collect();
    let names = names.map_err(LiveError::value)?;
    Ok(names.map_or(LiveValue::None, |names| LiveValue::List(list(names))))
}

fn info_or_none(info: Result<Option<(u64, i64)>, String>) -> Answer {
    let info = info.map_err(LiveError::value)?;
    Ok(info.map_or(LiveValue::None, |(bytes, at)| {
        LiveValue::List(vec![LiveValue::Int(bytes as i64), LiveValue::Int(at)])
    }))
}

impl Call<'_, '_> {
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
            text_or_none(files.read(id, &c.text(0)?, from, most.map(|n| n.max(4))))
        })
    }

    /// `file_write(path, text, append)`.
    fn file_write(&mut self) -> Answer {
        let LiveValue::Text(text) = self.arg(1) else {
            return Err(self.wrong(1, "a text"));
        };
        self.file_put(text.as_bytes())
    }

    fn file_put(&self, bytes: &[u8]) -> Answer {
        let append = !matches!(self.arg(2), LiveValue::None | LiveValue::Int(0));
        self.files(|c, id, files| {
            let written = files.write(id, &c.text(0)?, bytes, append);
            written.map_err(LiveError::value)?;
            Ok(LiveValue::None)
        })
    }

    /// `file_list(folder)`: without a folder the plugin's own.
    fn file_list(&mut self) -> Answer {
        self.files(|c, id, files| names_or_none(files.list(id, &c.folder(0)?)))
    }

    /// `file_info(path)`: its bytes, and when it was written.
    fn file_info(&mut self) -> Answer {
        self.files(|c, id, files| info_or_none(files.info(id, &c.text(0)?)))
    }
}
