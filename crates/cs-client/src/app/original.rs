//! The console commands of the original that the desktop client runs itself.

use super::*;
use cs_client::console_host::{self, ConsoleHost};
use cs_clientcore::console_dumps::{self, TimeRefresh};

impl Cs16App {
    /// Runs one of them; its lines go to the console.
    pub(super) fn original_command(&mut self, command: &str, args: &[String]) -> Vec<String> {
        let text = match command {
            "entities" => self.session.entity_list(),
            "upload" => {
                self.session.upload_custom_decal();
                String::new()
            }
            "fullserverinfo" => {
                if let [info] = args {
                    self.session.set_full_server_info(info);
                }
                String::new()
            }
            "spec_help" => {
                self.open_spectator_help();
                String::new()
            }
            "soundfade" => {
                let byte = |i: usize| args.get(i).and_then(|a| a.parse::<u8>().ok()).unwrap_or(0);
                self.audio.console_fade(byte(0), byte(1), byte(2), byte(3));
                String::new()
            }
            "soundinfo" => console_dumps::sound_info(self.audio.sound_format()),
            "soundlist" => console_dumps::sound_list(&self.audio.loaded_sounds()),
            "gl_dump" => self
                .runtime
                .as_ref()
                .map_or_else(String::new, |rt| rt.renderer.gl_dump()),
            "gl_texels" => format!(
                "Current uploaded texels: {}",
                cs_client::render::lighting::uploaded_texels()
            ),
            // 0x101bbce0
            "hideconsole" => {
                self.console_ui.open = false;
                self.sync_cursor_capture();
                String::new()
            }
            "timerefresh" => {
                let map = self.session.loaded_map();
                match console_host::time_refresh_refusal(&self.cvars, map) {
                    Some(why) => why.to_string(),
                    None => {
                        self.time_refresh = Some((TimeRefresh::default(), Instant::now()));
                        String::new()
                    }
                }
            }
            _ => self.host_answer(command, args),
        };
        text.lines().map(str::to_string).collect()
    }

    /// The commands the browser client answers alike.
    fn host_answer(&mut self, command: &str, args: &[String]) -> String {
        let dir = self.demo_dir();
        let vfs = self.vfs.as_ref();
        let read = |name: &str| {
            std::fs::read(dir.join(name))
                .ok()
                .or_else(|| vfs.and_then(|v| v.read_bytes(name).ok()))
        };
        let host = ConsoleHost {
            map: self.session.loaded_map(),
            local_server: self.session.is_local(),
            max_clients: self.session.max_clients(),
            read: &read,
        };
        let Some(mut answer) = console_host::answer(&mut self.cvars, command, args, &host) else {
            return String::new();
        };
        if let Err(why) = console_host::write_files(&dir, &answer.writes) {
            answer.text.push('\n');
            answer.text.push_str(&why);
        }
        answer.text
    }

    /// `spec_help` (`client.dll` `0x10058320`): the window "Spectator Mode".
    fn open_spectator_help(&mut self) {
        let text = |token: &str| {
            self.loc
                .as_ref()
                .map_or_else(|| token.to_string(), |l| l.resolve(token).to_string())
        };
        self.help_page = Some((
            text("#Cstrike_TitlesTXT_Spec_Help_Title"),
            text("#Cstrike_TitlesTXT_Spec_Help_Text"),
        ));
        self.motd_ui.open = true;
        self.sync_cursor_capture();
    }
}

/// One frame of `timerefresh`: turns `camera` and prints the time with the last step.
pub(super) fn step_time_refresh(
    running: &mut Option<(TimeRefresh, Instant)>,
    cvars: &mut CVarRegistry,
    camera: &mut Camera,
) {
    let Some((refresh, last)) = running else {
        return;
    };
    camera.yaw_deg += refresh.yaw_offset();
    let now = Instant::now();
    let line = refresh.step(now.duration_since(*last).as_secs_f32());
    *last = now;
    let done = refresh.done();
    if let Some(line) = line {
        cvars.info(line);
    }
    if done {
        *running = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(app: &mut Cs16App, line: &str) -> Vec<String> {
        let from = app.cvars.log_count();
        let actions = app.cvars.execute_script(line);
        app.process_actions(actions, None);
        app.cvars
            .log_since(from)
            .map(|l| l.text.trim_end().to_string())
            .filter(|l| !l.starts_with(']'))
            .collect()
    }

    #[test]
    fn a_client_without_a_game_answers_the_commands_of_the_original() {
        let mut app = Cs16App::new(LaunchConfig::default());
        for (line, answer) in [
            ("entities", ""),
            ("upload", "Upload without filename"),
            ("soundlist", "Total resident: 0"),
            ("mcache", "Cached models:"),
            ("delta_clear", "Clearing delta stats"),
            ("timerefresh", "No map loaded"),
            ("envmap zz", "No map loaded"),
            ("save", "Not playing a local game."),
            ("maxplayers", "\"maxplayers\" is \"1\""),
            (
                "removedemo",
                "removedemo <demoname> <segment to remove>\nSegment 1 cannot be removed",
            ),
        ] {
            assert_eq!(typed(&mut app, line).join("\n"), answer, "{line}");
        }
        assert!(typed(&mut app, "gl_texels")[0].starts_with("Current uploaded texels: "));
        assert_eq!(typed(&mut app, "delta_stats"), ["Delta Stats"]);
    }

    #[test]
    fn hideconsole_closes_the_console_and_spec_help_opens_a_window() {
        let mut app = Cs16App::new(LaunchConfig::default());
        app.console_ui.open = true;
        typed(&mut app, "hideconsole");
        assert!(!app.console_ui.open);
        assert!(!app.motd_ui.open);
        typed(&mut app, "spec_help");
        assert!(app.motd_ui.open);
        assert!(app.help_page.is_some());
    }

    #[test]
    fn timerefresh_turns_the_view_and_prints_one_time() {
        let mut cvars = CVarRegistry::default();
        let camera = Camera {
            position: Vec3::ZERO,
            yaw_deg: 10.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        };
        let mut running = Some((TimeRefresh::default(), Instant::now()));
        let from = cvars.log_count();
        let mut frames = 0;
        let mut turned = false;
        while running.is_some() && frames < 200 {
            let mut view = camera.clone();
            step_time_refresh(&mut running, &mut cvars, &mut view);
            turned |= (view.yaw_deg - camera.yaw_deg).abs() > 90.0;
            frames += 1;
        }
        assert_eq!(frames, 128);
        assert!(turned);
        let lines: Vec<_> = cvars.log_since(from).map(|l| l.text.clone()).collect();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains(" seconds ("), "{lines:?}");
    }
}
