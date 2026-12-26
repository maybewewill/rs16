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

namespace live {

/// What goes over at once. The file changes with the last piece.
inline constexpr size_t kPiece = 700;

inline Args piece_args(StrView path, bool append, size_t from, bool more, const Args &piece) {
    const auto at = static_cast<int64_t>(from);
    return Args().text(path).append(piece).integer(append).integer(at).integer(more);
}

} // namespace live

/// Puts `text` in the place of what is in the file, or behind it.
inline live::Answer write_file(StrView path, StrView text, bool append = false) {
    for (size_t from = 0;;) {
        size_t end = from + live::kPiece;
        if (end >= text.size()) {
            end = text.size();
        } else {
            // Never half a letter.
            while (end > from + 1 && (text.data()[end] & 0xC0) == 0x80) {
                --end;
            }
        }
        const bool more = end < text.size();
        live::Args piece;
        piece.text(StrView(text.data() + from, end - from));
        live::Answer answer("file_write", live::piece_args(path, append, from, more, piece));
        if (!answer.ok || !more) {
            return answer;
        }
        from = end;
    }
}

/// At most 4000 bytes of a file from the byte `from` on: `bytes(size)`. Behind the end there are
/// none, and `nullptr` stands for a file that is not there.
inline live::Answer read_bytes(StrView path, int64_t from = 0) {
    return {"file_bytes", live::Args().text(path).integer(from).integer(4000)};
}

/// As `read_bytes`, for a file of the game (permission `game_files`).
inline live::Answer read_game_bytes(StrView path, int64_t from = 0) {
    return {"game_file_bytes", live::Args().text(path).integer(from).integer(4000)};
}

/// Puts bytes in the place of what is in the file, or behind it.
inline live::Answer write_bytes(StrView path, const uint8_t *bytes, uint32_t size,
                                bool append = false) {
    for (uint32_t from = 0;;) {
        const bool more = size - from > live::kPiece;
        const uint32_t n = more ? static_cast<uint32_t>(live::kPiece) : size - from;
        live::Args piece;
        piece.bytes(bytes + from, n);
        live::Answer answer("file_put_bytes", live::piece_args(path, append, from, more, piece));
        if (!answer.ok || !more) {
            return answer;
        }
        from += n;
    }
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
/// Without a name it is the folder of the plugin. At most 4000 bytes of names come at once: the
/// next ones come with `from`, the number of names you have, until `list()` is 0.
inline live::Answer list_files(StrView folder = "", int64_t from = 0) {
    return {"file_list", live::Args().text(folder).integer(from).integer(4000)};
}

/// `list()` is 2 if there is such a file: its bytes and when it was written, in seconds since 1970,
/// both `integer()`.
inline live::Answer file_info(StrView path) { return {"file_info", live::Args().text(path)}; }

/// The text of a file of the game, like `maps/de_dust2.txt`, in pieces as `read_file` (permission
/// `game_files`). Maps, lists, sprites, `.ini` and `.txt` can be read; configuration, logs and what
/// may hold passwords cannot.
inline live::Answer read_game_file(StrView path, int64_t from = 0) {
    return {"game_file_read", live::Args().text(path).integer(from).integer(4000)};
}

/// As `list_files`, for a folder of the game: the names that can be read. The folder is read and
/// paid for with `from` 0; the next pages go on in the names from then.
inline live::Answer list_game_files(StrView folder = "", int64_t from = 0) {
    return {"game_file_list", live::Args().text(folder).integer(from).integer(4000)};
}

/// As `file_info`, for a file of the game.
inline live::Answer game_file_info(StrView path) {
    return {"game_file_info", live::Args().text(path)};
}

/// The hash of a text of at most 900 bytes in hexadecimal digits: `text()`. The kinds are `crc32`,
/// `md5`, `sha1`, `sha256`, `sha3_224` to `sha3_512` and `keccak_224` to `keccak_512`.
inline live::Answer hash(StrView text, StrView kind = "sha256") {
    return {"hash_text", live::Args().text(text).text(kind)};
}

/// The hash of a file in the folder of the plugin; no text if there is no such file.
inline live::Answer hash_file(StrView path, StrView kind = "sha256") {
    return {"hash_file", live::Args().text(path).text(kind)};
}

/// The hash of a file of the game (permission `game_files`) of at most 64 MB.
inline live::Answer hash_game_file(StrView path, StrView kind = "sha256") {
    return {"hash_game_file", live::Args().text(path).text(kind)};
}

/// A line in the log of the server, with its date and time.
inline live::Answer log_event(StrView line) { return {"log_event", live::Args().text(line)}; }

} // namespace cs16
