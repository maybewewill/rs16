//! What the players and the server have to know before a plugin can use it: files, sounds, models
//! of players and the names of items.

use cs_game::mod_hooks::NotListed;

use super::classes::lock;
use super::*;
use crate::own_models;

pub(super) const FUNCTIONS: &[Function] = &[
    ("file_load", Permission::Entities, Live, |c| {
        c.file_load(PluginFile::Generic)
    }),
    ("item_known", Permission::Entities, Live, |c| c.item_known()),
    ("model_load", Permission::Entities, Live, |c| {
        c.file_load(PluginFile::Model)
    }),
    ("player_model_known", Permission::Entities, Live, |c| {
        c.player_model_known()
    }),
    ("sound_known", Permission::Sound, Live, |c| c.sound_known()),
    ("sound_load", Permission::Sound, Live, |c| c.sound_load()),
];

/// The class of an item by the name that a plugin gives: with or without `weapon_`, `item_` or
/// `ammo_`, or as the buy command has it. `None` if a player cannot be given such a thing.
pub(in crate::server_host) fn item_class(name: &str) -> Option<String> {
    let name = name.trim().to_ascii_lowercase();
    let whole = ["", "weapon_", "item_", "ammo_"].map(|kind| format!("{kind}{name}"));
    let class = whole.into_iter().find(|class| cs_hooks::is_item(class));
    class.or_else(|| {
        let item = cs_amxx::item_named(&name)?;
        cs_hooks::is_item(item.name).then(|| item.name.to_string())
    })
}

impl Call<'_, '_> {
    /// `item_known(name)`: the class of the item.
    fn item_known(&mut self) -> Answer {
        let name = self.text(0)?;
        let class = item_class(&name).ok_or_else(|| {
            LiveError::value(format!(
                "there is no item `{name}` to give: a weapon as `weapon_ak47` or `ak47`, \
                 `item_kevlar`, `item_assaultsuit`, `item_thighpack` or ammo as `ammo_762nato`"
            ))
        })?;
        Ok(LiveValue::Text(class))
    }

    /// `player_model_known(name)`: an error if the server has no such model for players.
    fn player_model_known(&mut self) -> Answer {
        let name = self.text(0)?;
        let name = name.trim();
        // As `reset_model`.
        if name.is_empty() {
            return Ok(LiveValue::None);
        }
        let is_path = name.starts_with("models/") && name.ends_with(".mdl");
        // The name goes into the info string of the player, which the clients read.
        let wrong = name.contains(['\\', '"', ';']) || name.contains("..");
        if wrong || (name.contains('/') && !is_path) {
            let wanted = "a folder in models/player, like \"arctic\", or a file models/...mdl";
            return Err(self.wrong(0, wanted));
        }
        let file = match is_path {
            false => own_models::player_file(own_models::folder(self.eng, name)),
            true => name.to_string(),
        };
        let there = skins::there(self.eng, &file).is_some() || !self.eng.file_missing(&file);
        match there {
            true => Ok(LiveValue::None),
            false => Err(LiveError::value(format!(
                "there is no player model `{name}`: the server has no file {file}"
            ))),
        }
    }

    /// `sound_known(sample)`: an error if the players cannot hear it. What the plugin itself has
    /// wanted while it was loaded comes with the next map, as the log says.
    fn sound_known(&mut self) -> Answer {
        let sample = self.text(0)?;
        let wanted = |core: &ServerModHostCore| {
            let mut own = core.init_sounds.iter();
            own.any(|(id, name)| id == self.mod_id && *name == sample)
        };
        // A sentence of `sentences.txt` is no file.
        let there = sample.starts_with('!') && sample.len() > 1
            || self.eng.sound_index(&sample).is_some_and(|i| i != 0)
            || wanted(&lock(self.core));
        match there {
            true => Ok(LiveValue::None),
            false => Err(LiveError::value(format!(
                "the players do not have the sound `{sample}`: write \
                 `mod.precache_sound(\"{sample}\")` at the top of the file of the plugin"
            ))),
        }
    }

    /// `sound_load(sample)`: the players get the sound, if the map is just starting.
    fn sound_load(&mut self) -> Answer {
        let sample = self.text(0)?;
        listed(&sample, cs_hooks::precache_sound(self.eng, &sample))
    }

    /// `file_load(name)`, `model_load(name)`: the same for a file.
    fn file_load(&mut self, kind: fn(String) -> PluginFile) -> Answer {
        let name = self.text(0)?;
        listed(
            &name,
            cs_hooks::precache_file(self.eng, &kind(name.clone())),
        )
    }
}

fn listed(name: &str, done: Result<(), NotListed>) -> Answer {
    match done {
        Ok(()) => Ok(LiveValue::None),
        Err(why @ NotListed::Late) => Err(LiveError::Now(format!(
            "`{name}`: {why}. Such a call belongs at the top of the file of the plugin"
        ))),
        Err(why) => Err(LiveError::value(format!("`{name}`: {why}"))),
    }
}
