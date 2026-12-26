//! The models that the server has of its own: a zombie, for every plugin that writes
//! `model="zombie"`. The program in `zombie/` makes the files.

use cs_engine::EngineApi;

/// The name under which the server mounts these files. No plugin can have it as its id.
pub const OWN_MODELS_ID: &str = "own_models";
/// What plugins call it.
const NAME: &str = "zombie";
/// Its folder in `models/player`. Half-Life has a `zombie` there already, whose movements are not
/// those of Counter-Strike, and a player who has a file does not get the one of the server.
const FOLDER: &str = "zombie_torn";
/// Its claws, as the zombie sees them.
const CLAWS: &str = "models/v_zombie_torn.mdl";
/// The pitch of its cries, 100 is a player's.
pub(crate) const VOICE: f32 = 60.0;
/// The colour of a zombie that nobody would know for one, because its files are not there.
pub(crate) const GLOW: [u8; 3] = [80, 255, 80];

/// The file of a player model.
pub(crate) fn player_file(folder: &str) -> String {
    format!("models/player/{folder}/{folder}.mdl")
}

/// Whether the file is a player of Counter-Strike: Half-Life has no movements for the knife.
fn is_player(file: &[u8]) -> bool {
    let movement = b"ref_shoot_knife";
    file.windows(movement.len()).any(|w| w == movement)
}

/// The folder of a player model by the name that a plugin gives. A server that has a player model
/// `zombie` of its own keeps it.
pub(crate) fn folder<'a>(eng: &EngineApi<'_>, name: &'a str) -> &'a str {
    if name != NAME {
        return name;
    }
    let listed = |folder| eng.model_index(&player_file(folder)).is_some();
    let own = || eng.read_file(&player_file(NAME));
    match listed(FOLDER) || !listed(NAME) && !own().is_some_and(|f| is_player(&f)) {
        true => FOLDER,
        false => NAME,
    }
}

/// The name of a player model for plugins.
pub(crate) fn name(folder: &str) -> &str {
    if folder == FOLDER { NAME } else { folder }
}

/// The hands that belong to a player model, for the knife.
pub(crate) fn claws(folder: &str) -> Option<&'static str> {
    (folder == FOLDER).then_some(CLAWS)
}

/// The files with their places in the folder of the game. Players get them only when a plugin
/// uses them.
pub fn own_models() -> Vec<(String, Vec<u8>)> {
    let body = include_bytes!("../zombie/zombie_torn.mdl").to_vec();
    let claws = include_bytes!("../zombie/v_zombie_torn.mdl").to_vec();
    vec![(player_file(FOLDER), body), (CLAWS.to_string(), claws)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_assets::mdl::{StudioModel, StudioPoseData};

    #[test]
    fn the_zombie_moves_like_a_player_of_the_game() {
        let files = own_models();
        let [(place, body), (claws_place, claws)] = &files[..] else {
            panic!("{} files", files.len());
        };
        assert_eq!(place, "models/player/zombie_torn/zombie_torn.mdl");
        assert_eq!(super::claws(FOLDER), Some(claws_place.as_str()));
        assert_eq!(name(FOLDER), "zombie");
        assert!(is_player(body) && !is_player(claws));
        assert!(body.len() + claws.len() < 1_000_000);

        let body = StudioModel::parse(body).unwrap();
        // The movements are chosen by their numbers, so all have to be there in this order.
        assert_eq!(body.sequences.len(), 111);
        for (number, name) in [(0, "dummy"), (1, "idle1"), (3, "walk"), (4, "run")] {
            assert_eq!(body.sequences[number].label, name);
        }
        let aim = body.sequences.iter().find(|s| s.label == "ref_aim_knife");
        assert_eq!(aim.unwrap().num_blends, 9);
        // The last box is the one of the shield.
        assert_eq!(body.hitboxes.len(), 21);
        let hit = |group: i32| body.hitboxes.iter().any(|h| h.group == group);
        assert!((1..=7).all(hit), "head, chest, stomach, arms and legs");

        let claws = StudioModel::parse(claws).unwrap();
        // The movements of the knife.
        assert_eq!(claws.sequences.len(), 8);
        assert_eq!(claws.sequences[3].label, "draw");
    }

    /// Files of a map or of a plugin may be anything.
    #[test]
    fn a_damaged_model_is_refused_or_read_but_nothing_breaks() {
        for (place, file) in own_models() {
            // The table of the movements is the last one that the server needs, 176 bytes for each;
            // of the last one it reads 160.
            let number = |at: usize| i32::from_le_bytes(file[at..at + 4].try_into().unwrap());
            let needed = (number(168) + number(164) * 176 - 16) as usize;
            let parts = (0..16).map(|part| file.len() * part / 16);
            for end in parts.chain([needed - 1, needed]) {
                let cut = &file[..end];
                let read = StudioPoseData::parse(cut);
                assert_eq!(read.is_ok(), end >= needed, "{place}: {end} bytes");
                let _ = StudioModel::parse(cut);
            }
        }
        // Numbers and places of all tables, much too large and below zero.
        let (_, claws) = own_models().remove(1);
        for at in (72..244).step_by(4) {
            for wrong in [i32::MAX, 0x00ff_ffff, -1] {
                let mut damaged = claws.clone();
                damaged[at..at + 4].copy_from_slice(&wrong.to_le_bytes());
                let _ = StudioPoseData::parse(&damaged);
                let _ = StudioModel::parse(&damaged);
            }
        }
    }
}
