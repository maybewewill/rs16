//! Quake / GoldSrc command-line and `config.cfg` tokenizer.
//!
//! Supports double-quoted arguments, `;` command separators outside quotes,
//! and `//` line comments.

/// Parse a script or single console input into a sequence of commands,
/// where each command is a non-empty list of tokens `[name, arg1, arg2, ...]`.
pub fn parse_commands(input: &str) -> Vec<Vec<String>> {
    parse_commands_raw(input)
        .into_iter()
        .map(|(tokens, _)| tokens)
        .collect()
}

/// The text after the command name exactly as typed (`Cmd_Args`): quotes and inner spacing are
/// kept, a trailing run of whitespace is dropped. `chars[start..end]` is the whole command.
fn raw_args(chars: &[char], start: usize, end: usize) -> String {
    let mut i = start;
    if chars.get(i) == Some(&'"') {
        i += 1;
        while i < end && chars[i] != '"' {
            i += 1;
        }
        i = (i + 1).min(end);
    } else {
        while i < end && !chars[i].is_whitespace() {
            i += 1;
        }
    }
    while i < end && chars[i].is_whitespace() {
        i += 1;
    }
    chars[i..end]
        .iter()
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// [`parse_commands`] that also returns, per command, its raw argument text (`Cmd_Args`).
pub fn parse_commands_raw(input: &str) -> Vec<(Vec<String>, String)> {
    let mut commands: Vec<(Vec<String>, String)> = Vec::new();
    let mut cmd_start: Option<usize> = None;
    let mut current: Vec<String> = Vec::new();
    let mut token = String::new();
    let mut has_token = false;
    let mut in_quotes = false;

    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];

        if in_quotes {
            if ch == '"' {
                in_quotes = false;
                current.push(std::mem::take(&mut token));
                has_token = false;
            } else {
                token.push(ch);
            }
            i += 1;
            continue;
        }

        // Line comment `//` outside quotes
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            if has_token {
                current.push(std::mem::take(&mut token));
                has_token = false;
            }
            if !current.is_empty() {
                let raw = raw_args(&chars, cmd_start.unwrap_or(i), i);
                commands.push((std::mem::take(&mut current), raw));
            }
            cmd_start = None;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        match ch {
            '"' => {
                if has_token {
                    current.push(std::mem::take(&mut token));
                    has_token = false;
                }
                if current.is_empty() && cmd_start.is_none() {
                    cmd_start = Some(i);
                }
                in_quotes = true;
            }
            '\n' | '\r' | ';' => {
                if has_token {
                    current.push(std::mem::take(&mut token));
                    has_token = false;
                }
                if !current.is_empty() {
                    let raw = raw_args(&chars, cmd_start.unwrap_or(i), i);
                    commands.push((std::mem::take(&mut current), raw));
                }
                cmd_start = None;
            }
            c if c.is_whitespace() => {
                if has_token {
                    current.push(std::mem::take(&mut token));
                    has_token = false;
                }
            }
            other => {
                if !has_token && current.is_empty() && cmd_start.is_none() {
                    cmd_start = Some(i);
                }
                token.push(other);
                has_token = true;
            }
        }
        i += 1;
    }

    if has_token || in_quotes {
        current.push(token);
    }
    if !current.is_empty() {
        let raw = raw_args(&chars, cmd_start.unwrap_or(chars.len()), chars.len());
        commands.push((current, raw));
    }

    commands
}

/// The keys whose number is not their character (hw.dll `0x1031b690`).
const KEY_NUMBERS: &[(&str, i32)] = &[
    ("TAB", 9),
    ("ENTER", 13),
    ("ESCAPE", 27),
    ("SPACE", 32),
    ("SEMICOLON", 59),
    ("BACKSPACE", 127),
    ("UPARROW", 128),
    ("DOWNARROW", 129),
    ("LEFTARROW", 130),
    ("RIGHTARROW", 131),
    ("ALT", 132),
    ("CTRL", 133),
    ("SHIFT", 134),
    ("INS", 147),
    ("DEL", 148),
    ("PGDN", 149),
    ("PGUP", 150),
    ("HOME", 151),
    ("END", 152),
    ("KP_HOME", 160),
    ("KP_UPARROW", 161),
    ("KP_PGUP", 162),
    ("KP_LEFTARROW", 163),
    ("KP_5", 164),
    ("KP_RIGHTARROW", 165),
    ("KP_END", 166),
    ("KP_DOWNARROW", 167),
    ("KP_PGDN", 168),
    ("KP_ENTER", 169),
    ("KP_INS", 170),
    ("KP_DEL", 171),
    ("KP_SLASH", 172),
    ("KP_MINUS", 173),
    ("KP_PLUS", 174),
    ("CAPSLOCK", 175),
    ("KP_MUL", 176),
    ("WIN", 177),
    ("MWHEELDOWN", 239),
    ("MWHEELUP", 240),
    ("PAUSE", 255),
];

/// The number the engine has for a key (`Key_StringToKeynum`); -1 for a name it does not know.
pub fn key_number(name: &str) -> i32 {
    if let [c] = name.as_bytes() {
        return i32::from(c.to_ascii_lowercase());
    }
    // F1 to F12, MOUSE1 to MOUSE5, JOY1 to JOY4 and AUX1 to AUX32 follow each other.
    for (group, first, count) in [
        ("F", 135, 12),
        ("MOUSE", 241, 5),
        ("JOY", 203, 4),
        ("AUX", 207, 32),
    ] {
        let number = name
            .get(..group.len())
            .filter(|n| n.eq_ignore_ascii_case(group));
        let number = number.and_then(|_| name[group.len()..].parse::<i32>().ok());
        if let Some(n) = number.filter(|n| (1..=count).contains(n)) {
            return first + n - 1;
        }
    }
    let known = KEY_NUMBERS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name));
    known.map_or(-1, |(_, number)| *number)
}

/// C's `atoi`: the whole number a text begins with, else 0.
pub fn atoi(text: &str) -> i32 {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    sign * digits[..end].parse::<i32>().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quotes_semicolons_and_comments() {
        let cfg = r#"
            // Sample CS 1.6 config
            bind "w" "+forward"
            bind "SPACE" "+jump; +duck" // crouch-jump
            sensitivity "2.5"
            cl_crosshair_color "50 250 50"
            echo hello world; fps_max 100
        "#;
        let cmds = parse_commands(cfg);
        assert_eq!(cmds.len(), 6);
        assert_eq!(cmds[0], vec!["bind", "w", "+forward"]);
        assert_eq!(cmds[1], vec!["bind", "SPACE", "+jump; +duck"]);
        assert_eq!(cmds[2], vec!["sensitivity", "2.5"]);
        assert_eq!(cmds[3], vec!["cl_crosshair_color", "50 250 50"]);
        assert_eq!(cmds[4], vec!["echo", "hello", "world"]);
        assert_eq!(cmds[5], vec!["fps_max", "100"]);
    }

    #[test]
    fn raw_args_keep_quotes_and_spacing_like_cmd_args() {
        let cmds = parse_commands_raw(r#"rcon hostname "My Server"; say  "hi"  there // c"#);
        assert_eq!(cmds[0].0, vec!["rcon", "hostname", "My Server"]);
        assert_eq!(cmds[0].1, r#"hostname "My Server""#);
        assert_eq!(cmds[1].0, vec!["say", "hi", "there"]);
        assert_eq!(cmds[1].1, r#""hi"  there"#);
        let one = parse_commands_raw("status");
        assert_eq!(one[0].1, "");
        let q = parse_commands_raw(r#""rcon" a b"#);
        assert_eq!(q[0].1, "a b");
    }

    #[test]
    fn keys_have_the_numbers_of_the_engine() {
        let all = [
            "w", "W", "SPACE", "uparrow", "f12", "MOUSE1", "mwheelup", "AUX3", "KP_5",
        ];
        assert_eq!(
            all.map(key_number),
            [119, 119, 32, 128, 146, 241, 240, 209, 164]
        );
        assert_eq!((key_number("MOUSE6"), key_number("nokey")), (-1, -1));
    }

    #[test]
    fn atoi_reads_the_number_in_front() {
        let all = ["119", " -5x", "+7", "x", ""];
        assert_eq!(all.map(atoi), [119, -5, 7, 0, 0]);
    }
}
