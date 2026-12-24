//! Texts of engine commands that a server's console and a client print alike.

/// `Host_Version_f` (hw.dll `0x101d08a0`). The dedicated server's engine was built six minutes
/// before the client's.
pub fn version(build: i32, dedicated: bool) -> String {
    let time = if dedicated { "19:00:16" } else { "19:06:31" };
    format!(
        "Protocol version 48\nExe version 1.1.2.7 (cstrike)\nExe build: {time} Oct  7 2024 ({build})\n"
    )
}

/// `Host_Maps_f` and `COM_ListMaps` (hw.dll `0x101ce290`, `0x101b7fc0`): the maps whose file
/// name starts with the text; `*` is every one.
pub fn maps(args: &[String], maps: &[String]) -> String {
    let [wanted] = args else {
        return "Usage:  maps <substring>\nmaps * for full listing\n".to_string();
    };
    let prefix = if wanted == "*" {
        String::new()
    } else {
        wanted.to_ascii_lowercase()
    };
    let mut list: Vec<&String> = maps.iter().collect();
    list.sort();
    list.dedup();
    let mut out = String::from("-------------\n");
    for map in list {
        let file = format!("{map}.bsp");
        if file.to_ascii_lowercase().starts_with(&prefix) {
            out.push_str(&file);
            out.push('\n');
        }
    }
    out
}
