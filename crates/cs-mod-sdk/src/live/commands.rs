//! Commands: of a player's client, in a player's name, the plugins' own and whom an admin means.

use cs_mod_api::LiveValue;

use super::{Answer, ask};
use crate::{HostBridge, Player};

fn one(player: Option<Player>) -> LiveValue {
    player.map_or(LiveValue::None, |p| LiveValue::Entity(i64::from(p.0) + 1))
}

impl Player {
    /// The client runs `text` as typed into its console. Permission `client_cmd`.
    pub fn client_cmd(self, host: &mut impl HostBridge, text: &str) -> Answer<()> {
        let args = [one(Some(self)), LiveValue::Text(text.into())];
        ask(host, "player_client_cmd", &args)
    }

    /// The server takes `words` as a command the player has sent. Permission `client_cmd`.
    pub fn run_command(self, host: &mut impl HostBridge, words: &[&str]) -> Answer<()> {
        let mut args = vec![one(Some(self))];
        args.extend(words.iter().map(|w| LiveValue::Text((*w).into())));
        ask(host, "player_run_command", &args)
    }

    /// Whether the player may use a command that needs `flags`; who may not is told so.
    pub fn has_access(self, host: &mut impl HostBridge, flags: u32) -> Answer<bool> {
        let args = [one(Some(self)), LiveValue::Int(flags.into())];
        ask(host, "command_access", &args)
    }
}

/// Lists a command of this plugin for [`commands`]. Works while the module is loaded.
pub fn add_command(
    host: &mut impl HostBridge,
    name: &str,
    console: bool,
    description: &str,
    flags: u32,
) -> Answer<()> {
    let args = [
        LiveValue::Text(name.into()),
        LiveValue::Int(console.into()),
        LiveValue::Text(description.into()),
        LiveValue::Int(flags.into()),
    ];
    ask(host, "command_add", &args)
}

/// Every command of every plugin: `[name, description, flags, console, plugin]`.
pub fn commands(host: &mut impl HostBridge) -> Answer<Vec<LiveValue>> {
    ask(host, "commands", &[])
}

/// The one player `word` names, or `None` and the admin reads why, as AMX Mod X's `cmd_target`.
/// `flags`: 1 obey immunity, 2 the admin may name themselves, 4 only alive, 8 no bots.
pub fn find_target(
    host: &mut impl HostBridge,
    admin: Option<Player>,
    word: &str,
    flags: u32,
) -> Answer<Option<Player>> {
    let args = [
        one(admin),
        LiveValue::Text(word.into()),
        LiveValue::Int(flags.into()),
    ];
    ask(host, "find_target", &args)
}

/// Tells the players what an admin has done, as `amx_show_activity` says.
pub fn show_activity(host: &mut impl HostBridge, admin: Option<Player>, text: &str) -> Answer<()> {
    let args = [one(admin), LiveValue::Text(text.into())];
    ask(host, "show_activity", &args)
}
