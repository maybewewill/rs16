//! Files of a plugin and what the clients download, and lines in the log of the server.

use super::clients::tuple;
use super::*;

pub(super) const TOPIC: Topic = Topic {
    module: &[
        Method("read_file", "file_read", &["path"], from_live),
        Method(
            "write_file",
            "file_write",
            &["path", "text", "append?"],
            from_live,
        ),
        Method("delete_file", "file_delete", &["path"], yes_no),
        Method("rename_file", "file_rename", &["path", "to"], yes_no),
        Method("list_files", "file_list", &["folder?"], from_live),
        Method("file_info", "file_info", &["path"], tuple),
        Method("read_game_file", "game_file_read", &["path"], from_live),
        Method("list_game_files", "game_file_list", &["folder?"], from_live),
        Method("game_file_info", "game_file_info", &["path"], tuple),
        Method("hash", "hash_text", &["text", "kind?"], from_live),
        Method("hash_file", "hash_file", &["path", "kind?"], from_live),
        Method(
            "hash_game_file",
            "hash_game_file",
            &["path", "kind?"],
            from_live,
        ),
        Method("log_event", "log_event", &["text"], from_live),
    ],
    ..Topic::EMPTY
};
