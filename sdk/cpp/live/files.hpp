// Files of a plugin and what the clients download.

#pragma once

namespace cs16 {

/// A model (`models/x.mdl`) or sprite for the clients to download, while the module is loaded
/// (permission `entities`).
inline bool precache_model(StrView file) {
    return cs16_precache_model(file.data(), file.i32_len()) == 0;
}

/// Any other file for the clients to download.
inline bool precache_generic(StrView file) {
    return cs16_precache_generic(file.data(), file.i32_len()) == 0;
}

/// The text of a file in the plugin's own folder from the byte `from` on, at most 4000 bytes, up to
/// the end of a letter: `text()`. Behind the end it is empty. A file that is not there gives no
/// text either; `file_info` tells.
inline live::Answer read_file(StrView path, int64_t from = 0) {
    return {"file_read", live::Args().text(path).integer(from).integer(4000)};
}

/// Puts `text` in the place of what is in the file, or behind it. Path and text are at most 1000
/// bytes together: append the rest.
inline live::Answer write_file(StrView path, StrView text, bool append = false) {
    return {"file_write", live::Args().text(path).text(text).integer(append)};
}

/// Deletes a file or an empty folder: `integer()` is 1 if it was there.
inline live::Answer delete_file(StrView path) {
    return {"file_delete", live::Args().text(path)};
}

/// `integer()` is 1 if there was such a file. A file that has the new name is replaced.
inline live::Answer rename_file(StrView path, StrView to) {
    return {"file_rename", live::Args().text(path).text(to)};
}

/// `list()`, then as many `text()`: the names in a folder, those of folders with a `/` behind.
/// Without a name it is the folder of the plugin.
inline live::Answer list_files(StrView folder = "") {
    return {"file_list", live::Args().text(folder)};
}

/// `list()` is 2 if there is such a file: its bytes and when it was written, in seconds since 1970,
/// both `integer()`.
inline live::Answer file_info(StrView path) { return {"file_info", live::Args().text(path)}; }

/// A line in the log of the server, with its date and time.
inline live::Answer log_event(StrView line) { return {"log_event", live::Args().text(line)}; }

} // namespace cs16
