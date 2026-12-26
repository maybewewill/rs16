//! Files of a plugin and what the clients download, and lines in the log of the server.

use super::*;
use crate::plugin_files::PluginFiles;

pub(super) const FUNCTIONS: &[Function] = &[
    ("file_read", Permission::Files, Live, |c| c.file_read()),
    ("file_write", Permission::Files, Live, |c| c.file_write()),
    ("file_delete", Permission::Files, Live, |c| {
        c.files(|c, id, files| Ok(files.delete(id, &c.text(0)?).map(LiveValue::from)))
    }),
    ("file_rename", Permission::Files, Live, |c| {
        c.files(|c, id, files| {
            Ok(files
                .rename(id, &c.text(0)?, &c.text(1)?)
                .map(LiveValue::from))
        })
    }),
    ("file_list", Permission::Files, Live, |c| c.file_list()),
    ("file_info", Permission::Files, Live, |c| c.file_info()),
    ("log_event", Permission::Files, Live, |c| {
        let line = c.text(0)?;
        c.eng.log_print_unwatched(&line);
        Ok(LiveValue::None)
    }),
];

impl Call<'_, '_> {
    fn files(
        &self,
        act: impl FnOnce(&Self, &str, &mut PluginFiles) -> Result<Result<LiveValue, String>, LiveError>,
    ) -> Answer {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        act(self, self.mod_id, &mut core.files)?.map_err(LiveError::value)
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
            let text = files.read(id, &c.text(0)?, from, most.map(|n| n.max(4)));
            Ok(text.map(|text| text.map_or(LiveValue::None, LiveValue::Text)))
        })
    }

    /// `file_write(path, text, append)`.
    fn file_write(&mut self) -> Answer {
        let LiveValue::Text(text) = self.arg(1) else {
            return Err(self.wrong(1, "a text"));
        };
        let append = !matches!(self.arg(2), LiveValue::None | LiveValue::Int(0));
        self.files(|c, id, files| {
            let done = files.write(id, &c.text(0)?, text, append);
            Ok(done.map(|()| LiveValue::None))
        })
    }

    /// `file_list(folder)`: without a folder the plugin's own.
    fn file_list(&mut self) -> Answer {
        self.files(|c, id, files| {
            let path = match c.arg(0) {
                LiveValue::None => String::new(),
                _ => c.text(0)?,
            };
            let names = files.list(id, &path);
            Ok(names.map(|names| {
                names.map_or(LiveValue::None, |names| {
                    LiveValue::List(names.into_iter().map(LiveValue::Text).collect())
                })
            }))
        })
    }

    /// `file_info(path)`: its bytes, and when it was written.
    fn file_info(&mut self) -> Answer {
        self.files(|c, id, files| {
            let info = files.info(id, &c.text(0)?);
            Ok(info.map(|info| {
                info.map_or(LiveValue::None, |(bytes, at)| {
                    LiveValue::List(vec![LiveValue::Int(bytes as i64), LiveValue::Int(at)])
                })
            }))
        })
    }
}
