//! The console commands of the original that the browser client runs itself. It has no game
//! folder to write to and no renderer to ask here.

use super::*;
use cs_client::console_host::{self, ConsoleHost};
use cs_clientcore::console_dumps;

impl WebClientState {
    /// Runs one of them; its lines go to the console.
    pub(super) fn original_command(&mut self, command: &str, args: &[String]) {
        let text = match command {
            "entities" => match &self.session {
                SessionMode::Idle => String::new(),
                SessionMode::Local { game } => {
                    let c = game.connection();
                    console_dumps::entity_list(&c.frames().entities, c.precache())
                }
                SessionMode::Remote { conn, .. } => {
                    console_dumps::entity_list(&conn.frames().entities, conn.precache())
                }
            },
            "upload" => {
                match &mut self.session {
                    SessionMode::Idle => {}
                    SessionMode::Local { game } => game.connection_mut().upload_custom_decal(),
                    SessionMode::Remote { conn, .. } => conn.upload_custom_decal(),
                }
                String::new()
            }
            "spec_help" => {
                if let Some(hud) = session_hud_mut(&mut self.session) {
                    hud.show_vgui_menu(VguiMenuState::window(WINDOW_SPECTATOR_HELP));
                }
                String::new()
            }
            "fullserverinfo" => {
                if let [info] = args {
                    match &mut self.session {
                        SessionMode::Idle => {}
                        SessionMode::Local { game } => {
                            game.connection_mut().set_full_server_info(info);
                        }
                        SessionMode::Remote { conn, .. } => conn.set_full_server_info(info),
                    }
                }
                String::new()
            }
            "gl_texels" => format!(
                "Current uploaded texels: {}",
                cs_client::render::lighting::uploaded_texels()
            ),
            // The view is not turned here; why it would not start is said all the same.
            "timerefresh" => {
                console_host::time_refresh_refusal(&self.cvars, self.loaded_map.as_deref())
                    .unwrap_or_default()
                    .to_string()
            }
            "hideconsole" => {
                self.console_ui.open = false;
                String::new()
            }
            _ => self.host_answer(command, args),
        };
        for line in text.lines() {
            self.cvars.info(line);
        }
    }

    /// The commands the desktop client answers alike.
    fn host_answer(&mut self, command: &str, args: &[String]) -> String {
        let max_clients = match &self.session {
            SessionMode::Idle => None,
            SessionMode::Local { game } => game.connection().server_info(),
            SessionMode::Remote { conn, .. } => conn.server_info(),
        }
        .map_or(0, |i| i.max_clients);
        let vfs = self.vfs.as_ref();
        let read = |name: &str| vfs.and_then(|v| v.read_bytes(name).ok());
        let host = ConsoleHost {
            map: self.loaded_map.as_deref(),
            local_server: matches!(self.session, SessionMode::Local { .. }),
            max_clients,
            read: &read,
        };
        let Some(answer) = console_host::answer(&mut self.cvars, command, args, &host) else {
            return String::new();
        };
        let mut text = answer.text;
        for (name, _) in &answer.writes {
            text.push_str(&format!("\nERROR: couldn't create {name}."));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_console_answers_the_commands_of_the_original() {
        let mut st = WebClientState::default();
        for (line, answer) in [
            ("save", "Not playing a local game."),
            ("maxplayers", "\"maxplayers\" is \"1\""),
            ("delta_clear", "Clearing delta stats"),
            ("delta_stats", "Delta Stats"),
            ("mcache", "Cached models:"),
            ("timerefresh", "No map loaded"),
        ] {
            let from = st.cvars.log_count();
            let actions = st.cvars.execute_script(line);
            st.process_actions(actions);
            let lines: Vec<String> = st
                .cvars
                .log_since(from)
                .map(|l| l.text.trim_end().to_string())
                .filter(|l| !l.starts_with(']'))
                .collect();
            assert_eq!(lines.join("\n"), answer, "{line}");
        }
    }
}
