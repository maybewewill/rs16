//! What plugins do with commands: on a player's client and in a player's name, their own commands,
//! and whom an admin means by a word. The rules and texts are those of AMX Mod X's `amxmisc`.

use cs_mod_api::Permission::{ClientCmd, Commands, Messages};

use super::classes::player_value;
use super::*;

const PRINT_CONSOLE: i32 = 2;
const PRINT_CHAT: i32 = 3;

const ADMIN_IMMUNITY: u32 = 1 << 0;
const ADMIN_ADMIN: u32 = 1 << 24;
const ADMIN_USER: u32 = 1 << 25;

const OBEY_IMMUNITY: i64 = 1 << 0;
const ALLOW_SELF: i64 = 1 << 1;
const ONLY_ALIVE: i64 = 1 << 2;
const NO_BOTS: i64 = 1 << 3;

/// The most commands one plugin tells about.
const MAX_COMMANDS: usize = 256;
/// What a client takes as one line of commands.
const MAX_CLIENT_CMD: usize = 190;

/// A plugin lists its own commands, reads the list and asks who may use one without a
/// permission: a command with `flags=` has to work in every plugin that has commands.
pub(super) fn is_read(name: &str) -> bool {
    matches!(name, "command_add" | "command_access" | "commands")
}

pub(super) const FUNCTIONS: &[Function] = &[
    ("player_client_cmd", ClientCmd, Live, |c| c.client_cmd()),
    ("player_run_command", ClientCmd, Live, |c| c.run_command()),
    ("command_add", Commands, Load, |c| c.command_add()),
    ("command_access", Commands, Live, |c| c.command_access()),
    ("commands", Commands, Live, |c| c.commands()),
    ("find_target", Commands, Live, |c| c.find_target()),
    ("show_activity", Messages, Live, |c| c.show_activity()),
];

/// A command as its plugin told about it.
struct Command {
    mod_id: String,
    name: String,
    description: String,
    flags: u32,
    console: bool,
}

#[derive(Default)]
pub(in crate::server_host) struct PluginCommands(Vec<Command>);

impl PluginCommands {
    pub fn forget_mod(&mut self, mod_id: &str) {
        self.0.retain(|c| c.mod_id != mod_id);
    }
}

impl Call<'_, '_> {
    /// A text of one or more arguments, with no byte that ends it early.
    fn line(&self, of: &str, at: usize) -> Result<String, LiveError> {
        let text = self.text(at)?;
        if text.contains('\0') {
            return Err(LiveError::value(format!("{of}: the text holds a NUL byte")));
        }
        Ok(text)
    }

    /// The admin flags of a player, as AMX Mod X counts them when its machine is there.
    fn admin_bits(&self, slot: u8) -> u32 {
        let (amxx, services) = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            (core.amxx.clone(), core.services.clone())
        };
        match amxx.as_ref().and_then(|a| a.try_lock().ok()) {
            Some(amxx) => amxx.user_flags(slot) as u32,
            None => services.lock().admins.player_flags(slot).bits(),
        }
    }

    fn is_admin(&self, slot: u8) -> bool {
        let flags = self.admin_bits(slot);
        flags != 0 && flags & ADMIN_USER == 0
    }

    /// `player or nothing, text`: the client runs `text` as typed into its console; nothing is
    /// everybody. Bots have no console.
    fn client_cmd(&mut self) -> Answer {
        const OF: &str = "player.client_cmd";
        let only = self.player_or_none(0)?;
        let text = self.line(OF, 1)?;
        if text.trim().is_empty() || text.len() > MAX_CLIENT_CMD {
            return Err(LiveError::value(format!(
                "{OF}: the text is empty or longer than {MAX_CLIENT_CMD} bytes"
            )));
        }
        let line = format!("{text}\n");
        for slot in only.map_or(0..self.eng.max_clients(), |s| s..s + 1) {
            if self.eng.is_client_active(slot) && !self.eng.is_fake_client(slot) {
                self.eng.stufftext(slot, &line);
            }
        }
        Ok(LiveValue::None)
    }

    /// `player, word...`: the server takes the words as a command the player has sent.
    fn run_command(&mut self) -> Answer {
        const OF: &str = "player.run_command";
        let slot = self.player(0)?;
        let mut argv = Vec::new();
        for at in 1..self.args.len() {
            if matches!(self.arg(at), LiveValue::None) {
                break;
            }
            argv.push(self.line(OF, at)?);
        }
        if argv.first().is_none_or(|name| name.is_empty()) {
            return Err(LiveError::value(format!("{OF}: there is no command")));
        }
        self.with_hooks(|eng, hooks| hooks.run_client_command(slot, eng, &argv));
        Ok(LiveValue::None)
    }

    /// `name, console, description, flags`: what `commands` lists.
    fn command_add(&mut self) -> Answer {
        const OF: &str = "add_command";
        let name = self.line(OF, 0)?;
        let console = self.yes(1)?;
        let description = self.line(OF, 2)?;
        let flags = self.int(3)? as u32;
        if name.is_empty() {
            return Err(LiveError::value(format!("{OF}: the command has no name")));
        }
        self.classes(|classes| {
            let all = &mut classes.commands.0;
            all.retain(|c| {
                c.mod_id != self.mod_id
                    || c.console != console
                    || !c.name.eq_ignore_ascii_case(&name)
            });
            if all.iter().filter(|c| c.mod_id == self.mod_id).count() >= MAX_COMMANDS {
                return Err(LiveError::value(format!(
                    "{OF}: this plugin has {MAX_COMMANDS} commands already"
                )));
            }
            all.push(Command {
                mod_id: self.mod_id.to_string(),
                name,
                description,
                flags,
                console,
            });
            Ok(LiveValue::None)
        })
    }

    /// `player or nothing, flags`: whether the player may use a command that needs `flags`, as
    /// AMX Mod X's `cmd_access`. Who may not is told so. Nothing is the server's console.
    fn command_access(&mut self) -> Answer {
        let player = self.player_or_none(0)?;
        let need = self.int(1)? as u32;
        let may = match player {
            None => true,
            Some(_) if need == 0 => true,
            Some(slot) if need == ADMIN_ADMIN => self.is_admin(slot),
            Some(slot) => self.admin_bits(slot) & need != 0,
        };
        if let (false, Some(slot)) = (may, player) {
            self.eng
                .client_print(slot, "You have no access to that command\n");
        }
        Ok(LiveValue::Int(may.into()))
    }

    /// Every command of every plugin: `[name, description, flags, console, plugin]`.
    fn commands(&mut self) -> Answer {
        Ok(LiveValue::List(self.classes(|classes| {
            let row = |c: &Command| {
                LiveValue::List(vec![
                    LiveValue::Text(c.name.clone()),
                    LiveValue::Text(c.description.clone()),
                    LiveValue::Int(c.flags.into()),
                    LiveValue::Int(c.console.into()),
                    LiveValue::Text(c.mod_id.clone()),
                ])
            };
            classes.commands.0.iter().map(row).collect()
        })))
    }

    fn name_of(&self, slot: u8) -> String {
        self.eng.client_key(slot, "name").unwrap_or("").to_string()
    }

    /// A line in the console of an admin, or in the server's.
    fn tell(&mut self, admin: Option<u8>, text: &str) {
        match admin {
            Some(slot) if !self.eng.is_fake_client(slot) => {
                cs_amxx::client_print(self.eng, slot, PRINT_CONSOLE, text);
            }
            Some(_) => {}
            None => tracing::info!("{text}"),
        }
    }

    /// `admin or nothing, word, flags`: the one player `word` names, or nothing and the admin
    /// reads why. A word is a part of a name, a whole auth id, or `#` and a userid.
    fn find_target(&mut self) -> Answer {
        let admin = self.player_or_none(0)?;
        let word = self.line("find_target", 1)?;
        let flags = match self.arg(2) {
            LiveValue::None => OBEY_IMMUNITY,
            _ => self.int(2)?,
        };
        let here: Vec<u8> = (0..self.eng.max_clients())
            .filter(|s| self.eng.is_client_active(*s))
            .collect();
        let part = word.to_lowercase();
        let named = |s: &&u8| !part.is_empty() && self.name_of(**s).to_lowercase().contains(&part);
        let mut by_name = here.iter().filter(named);
        let target = match (by_name.next(), by_name.next()) {
            (Some(_), Some(_)) => {
                self.tell(
                    admin,
                    "There is more than one client matching your argument",
                );
                return Ok(LiveValue::None);
            }
            (Some(&one), None) => Some(one),
            (None, _) => here
                .iter()
                .copied()
                .find(|s| !word.is_empty() && self.eng.client_auth_id(*s) == word)
                .or_else(|| {
                    let number: i32 = word.strip_prefix('#')?.parse().ok()?;
                    here.iter()
                        .copied()
                        .find(|s| self.eng.client_userid(*s) == number)
                }),
        };
        let Some(target) = target else {
            self.tell(admin, "Client with that name or userid not found");
            return Ok(LiveValue::None);
        };
        let themselves = flags & ALLOW_SELF != 0 && admin == Some(target);
        let name = self.name_of(target);
        let alive = self
            .eng
            .ent(self.eng.client_edict(target))
            .is_some_and(|v| v.health > 0.0 && v.deadflag == 0);
        let refused = if flags & OBEY_IMMUNITY != 0
            && !themselves
            && self.admin_bits(target) & ADMIN_IMMUNITY != 0
        {
            Some(format!("Client \"{name}\" has immunity"))
        } else if flags & ONLY_ALIVE != 0 && !alive {
            Some(format!(
                "That action can't be performed on dead client \"{name}\""
            ))
        } else if flags & NO_BOTS != 0 && self.eng.is_fake_client(target) {
            Some(format!("That action can't be performed on bot \"{name}\""))
        } else {
            None
        };
        match refused {
            Some(why) => {
                self.tell(admin, &why);
                Ok(LiveValue::None)
            }
            None => Ok(player_value(target)),
        }
    }

    /// `admin or nothing, text`: tells the players what an admin has done, with or without the
    /// name, as `amx_show_activity` says.
    fn show_activity(&mut self) -> Answer {
        let admin = self.player_or_none(0)?;
        let text = self.line("show_activity", 1)?;
        if self.eng.cvar_str("amx_show_activity").is_none() {
            self.eng.register_cvar("amx_show_activity", "2", 0);
        }
        let how = self.eng.cvar_f32("amx_show_activity") as i32;
        let (name, prefix) = match admin {
            Some(slot) => {
                let prefix = match self.is_admin(slot) {
                    true => "ADMIN",
                    false => "PLAYER",
                };
                (self.name_of(slot), prefix)
            }
            None => (self.eng.cvar_str("hostname").unwrap_or_default(), "ADMIN"),
        };
        let named = format!("{prefix} {name}: {text}");
        let hidden = format!("{prefix}: {text}");
        for slot in 0..self.eng.max_clients() {
            if !self.eng.is_client_active(slot) || self.eng.is_fake_client(slot) {
                continue;
            }
            let admin_reads = self.is_admin(slot);
            let line = match how {
                1 => Some(&hidden),
                2 => Some(&named),
                3 => Some(if admin_reads { &named } else { &hidden }),
                4 => admin_reads.then_some(&named),
                5 => admin_reads.then_some(&hidden),
                _ => None,
            };
            if let Some(line) = line {
                cs_amxx::client_print(self.eng, slot, PRINT_CHAT, line);
            }
        }
        Ok(LiveValue::None)
    }
}
