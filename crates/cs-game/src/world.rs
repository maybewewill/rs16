//! The map's world and the static entities every map has: `worldspawn` (`CWorld`), the spawn
//! points, the brush entities with no logic yet, and the choice of a spawn point.

use cs_assets::bsp::SpawnTeam;
use cs_engine::consts::{
    EF_NODRAW, FL_CLIENT, FL_FROZEN, FL_WORLDBRUSH, MOVETYPE_NOCLIP, MOVETYPE_NONE, MOVETYPE_PUSH,
    SOLID_BSP, SOLID_NOT,
};
use cs_engine::{EdictId, EngineApi, ForceUnmodified};
use glam::Vec3;

use crate::GameState;
use crate::entity::GameEntity;
use crate::menus::atoi;
use crate::player::{dmg, player_slot, take_damage};

/// `MAX_PLAYER_USE_RADIUS` (ReGameDLL `player.h`, read 2026-11-22): how close to a spawn point
/// another player makes it unusable.
pub const MAX_PLAYER_USE_RADIUS: f32 = 64.0;

/// `kRenderTransTexture`.
const RENDER_TRANS_TEXTURE: u8 = 2;
/// `CONTENTS_LADDER`: the `skin` of a ladder entity (the same value as `cs_engine::CONTENTS_LADDER`,
/// which is an `i32`; `skin` is an `i16`).
const CONTENTS_LADDER: i16 = -16;
/// The classname of the CT spawn points.
pub const CT_SPAWN_CLASS: &str = "info_player_start";
/// The classname of the terrorist spawn points.
pub const T_SPAWN_CLASS: &str = "info_player_deathmatch";
/// The classname of the VIP spawn points.
pub const VIP_SPAWN_CLASS: &str = "info_vip_start";

/// `sPlayerModelFiles` without the two Condition Zero models (ReGameDLL `client.cpp`,
/// function `ClientPrecache`, read 2026-11-22).
const PLAYER_MODELS: [&str; 10] = [
    "models/player.mdl",
    "models/player/leet/leet.mdl",
    "models/player/gign/gign.mdl",
    "models/player/vip/vip.mdl",
    "models/player/gsg9/gsg9.mdl",
    "models/player/guerilla/guerilla.mdl",
    "models/player/arctic/arctic.mdl",
    "models/player/sas/sas.mdl",
    "models/player/terror/terror.mdl",
    "models/player/urban/urban.mdl",
];

/// The `PRECACHE_MODEL` calls of `ClientPrecache` that follow the player models (ReGameDLL
/// `client.cpp` 4095-4140, read 2026-11-22): the third-person models of the weapons and their
/// shield variants, and a few world models. `pev->weaponmodel` is a model index looked up by
/// name (`MODEL_INDEX(STRING(pev->weaponmodel))` in `AddToFullPack`), so a weapon whose
/// `p_*.mdl` is not here has no model in the hands of the player on the other clients.
const CLIENT_WEAPON_MODELS: [&str; 44] = [
    "models/p_ak47.mdl",
    "models/p_aug.mdl",
    "models/p_awp.mdl",
    "models/p_c4.mdl",
    "models/w_c4.mdl",
    "models/p_deagle.mdl",
    "models/shield/p_shield_deagle.mdl",
    "models/p_flashbang.mdl",
    "models/shield/p_shield_flashbang.mdl",
    "models/p_hegrenade.mdl",
    "models/shield/p_shield_hegrenade.mdl",
    "models/p_glock18.mdl",
    "models/shield/p_shield_glock18.mdl",
    "models/p_p228.mdl",
    "models/shield/p_shield_p228.mdl",
    "models/p_smokegrenade.mdl",
    "models/shield/p_shield_smokegrenade.mdl",
    "models/p_usp.mdl",
    "models/shield/p_shield_usp.mdl",
    "models/p_fiveseven.mdl",
    "models/shield/p_shield_fiveseven.mdl",
    "models/p_knife.mdl",
    "models/shield/p_shield_knife.mdl",
    "models/w_flashbang.mdl",
    "models/w_hegrenade.mdl",
    "models/p_sg550.mdl",
    "models/p_g3sg1.mdl",
    "models/p_m249.mdl",
    "models/p_m3.mdl",
    "models/p_m4a1.mdl",
    "models/p_mac10.mdl",
    "models/p_mp5.mdl",
    "models/p_ump45.mdl",
    "models/p_p90.mdl",
    "models/p_scout.mdl",
    "models/p_sg552.mdl",
    "models/w_smokegrenade.mdl",
    "models/p_tmp.mdl",
    "models/p_elite.mdl",
    "models/p_xm1014.mdl",
    "models/p_galil.mdl",
    "models/p_famas.mdl",
    "models/p_shield.mdl",
    "models/w_shield.mdl",
];

/// The sprites `ClientPrecache` precaches after the shadow (client.cpp 4342-4358, vanilla).
const CLIENT_SMOKE_SPRITES: [&str; 14] = [
    "sprites/wall_puff1.spr",
    "sprites/wall_puff2.spr",
    "sprites/wall_puff3.spr",
    "sprites/wall_puff4.spr",
    "sprites/black_smoke1.spr",
    "sprites/black_smoke2.spr",
    "sprites/black_smoke3.spr",
    "sprites/black_smoke4.spr",
    "sprites/fast_wallpuff1.spr",
    "sprites/pistol_smoke1.spr",
    "sprites/pistol_smoke2.spr",
    "sprites/rifle_smoke1.spr",
    "sprites/rifle_smoke2.spr",
    "sprites/rifle_smoke3.spr",
];

/// The `PRECACHE_SOUND` calls of `ClientPrecache` that come before the models (ReGameDLL
/// `client.cpp`, read 2026-11-22).
const CLIENT_SOUNDS: [&str; 110] = [
    "weapons/dryfire_pistol.wav",
    "weapons/dryfire_rifle.wav",
    "player/pl_shot1.wav",
    "player/pl_die1.wav",
    "player/headshot1.wav",
    "player/headshot2.wav",
    "player/headshot3.wav",
    "player/bhit_flesh-1.wav",
    "player/bhit_flesh-2.wav",
    "player/bhit_flesh-3.wav",
    "player/bhit_kevlar-1.wav",
    "player/bhit_helmet-1.wav",
    "player/die1.wav",
    "player/die2.wav",
    "player/die3.wav",
    "player/death6.wav",
    "radio/locknload.wav",
    "radio/letsgo.wav",
    "radio/moveout.wav",
    "radio/com_go.wav",
    "radio/rescued.wav",
    "radio/rounddraw.wav",
    "items/kevlar.wav",
    "items/ammopickup2.wav",
    "items/nvg_on.wav",
    "items/nvg_off.wav",
    "items/equip_nvg.wav",
    "weapons/c4_beep1.wav",
    "weapons/c4_beep2.wav",
    "weapons/c4_beep3.wav",
    "weapons/c4_beep4.wav",
    "weapons/c4_beep5.wav",
    "weapons/c4_explode1.wav",
    "weapons/c4_plant.wav",
    "weapons/c4_disarm.wav",
    "weapons/c4_disarmed.wav",
    "weapons/explode3.wav",
    "weapons/explode4.wav",
    "weapons/explode5.wav",
    "player/sprayer.wav",
    "player/pl_fallpain2.wav",
    "player/pl_fallpain3.wav",
    "player/pl_snow1.wav",
    "player/pl_snow2.wav",
    "player/pl_snow3.wav",
    "player/pl_snow4.wav",
    "player/pl_snow5.wav",
    "player/pl_snow6.wav",
    "player/pl_step1.wav",
    "player/pl_step2.wav",
    "player/pl_step3.wav",
    "player/pl_step4.wav",
    "common/npc_step1.wav",
    "common/npc_step2.wav",
    "common/npc_step3.wav",
    "common/npc_step4.wav",
    "player/pl_metal1.wav",
    "player/pl_metal2.wav",
    "player/pl_metal3.wav",
    "player/pl_metal4.wav",
    "player/pl_dirt1.wav",
    "player/pl_dirt2.wav",
    "player/pl_dirt3.wav",
    "player/pl_dirt4.wav",
    "player/pl_duct1.wav",
    "player/pl_duct2.wav",
    "player/pl_duct3.wav",
    "player/pl_duct4.wav",
    "player/pl_grate1.wav",
    "player/pl_grate2.wav",
    "player/pl_grate3.wav",
    "player/pl_grate4.wav",
    "player/pl_slosh1.wav",
    "player/pl_slosh2.wav",
    "player/pl_slosh3.wav",
    "player/pl_slosh4.wav",
    "player/pl_tile1.wav",
    "player/pl_tile2.wav",
    "player/pl_tile3.wav",
    "player/pl_tile4.wav",
    "player/pl_tile5.wav",
    "player/pl_swim1.wav",
    "player/pl_swim2.wav",
    "player/pl_swim3.wav",
    "player/pl_swim4.wav",
    "player/pl_ladder1.wav",
    "player/pl_ladder2.wav",
    "player/pl_ladder3.wav",
    "player/pl_ladder4.wav",
    "player/pl_wade1.wav",
    "player/pl_wade2.wav",
    "player/pl_wade3.wav",
    "player/pl_wade4.wav",
    "debris/wood1.wav",
    "debris/wood2.wav",
    "debris/wood3.wav",
    "plats/train_use1.wav",
    "plats/vehicle_ignition.wav",
    "buttons/spark5.wav",
    "buttons/spark6.wav",
    "debris/glass1.wav",
    "debris/glass2.wav",
    "debris/glass3.wav",
    // `SOUND_FLASHLIGHT_ON` and `SOUND_FLASHLIGHT_OFF` (the same file), between the glass and
    // the body splat.
    "items/flashlight1.wav",
    "common/bodysplat.wav",
    "player/pl_pain2.wav",
    "player/pl_pain4.wav",
    "player/pl_pain5.wav",
    "player/pl_pain6.wav",
    "player/pl_pain7.wav",
];

/// The `PRECACHE_SOUND` calls of `ClientPrecache` that follow the models and the bounds it
/// forces (client.cpp 4328-4338): the weapon-select sounds of the HUD and the Geiger counter.
const CLIENT_HUD_SOUNDS: [&str; 11] = [
    "common/wpn_hudoff.wav",
    "common/wpn_hudon.wav",
    "common/wpn_moveselect.wav",
    "common/wpn_select.wav",
    "common/wpn_denyselect.wav",
    "player/geiger6.wav",
    "player/geiger5.wav",
    "player/geiger4.wav",
    "player/geiger3.wav",
    "player/geiger2.wav",
    "player/geiger1.wav",
];

/// The `PRECACHE_GENERIC` calls of `ClientPrecache` (client.cpp 4361-4364): the textures of the
/// scope overlay, which the engine also asks the client to check (`force_exactfile`).
const CLIENT_GENERIC: [&str; 4] = [
    "sprites/scope_arc.tga",
    "sprites/scope_arc_nw.tga",
    "sprites/scope_arc_ne.tga",
    "sprites/scope_arc_sw.tga",
];

/// The files `ClientPrecache` holds the clients to exactly (`mp.dll 0x10063cad`).
const FORCED_FILES: [&str; 11] = [
    "sprites/black_smoke1.spr",
    "sprites/black_smoke2.spr",
    "sprites/black_smoke3.spr",
    "sprites/black_smoke4.spr",
    "sprites/fast_wallpuff1.spr",
    "sprites/smokepuff.spr",
    "sprites/gas_puff_01.spr",
    "sprites/scope_arc.tga",
    "sprites/scope_arc_nw.tga",
    "sprites/scope_arc_ne.tga",
    "sprites/scope_arc_sw.tga",
];

/// The bounds of [`PLAYER_MODELS`] (`mp.dll 0x10063c27`): mins, maxs.
const PLAYER_BOUNDS: ([f32; 3], [f32; 3]) = ([-38.0, -24.0, -41.0], [38.0, 24.0, 41.0]);

/// The bounds `ClientPrecache` holds the models of the weapons to (`mp.dll 0x10063d85`, the
/// values for a game directory other than `czero`): mins, maxs, models.
const FORCED_BOUNDS: [([f32; 3], [f32; 3], &[&str]); 11] = [
    (
        [-12.0, -6.0, -22.0],
        [12.0, 6.0, 22.0],
        &[
            "models/p_deagle.mdl",
            "models/p_p228.mdl",
            "models/p_elite.mdl",
            "models/p_usp.mdl",
            "models/p_fiveseven.mdl",
            "models/p_glock18.mdl",
        ],
    ),
    (
        [-25.0, -19.0, -21.0],
        [25.0, 23.0, 21.0],
        &["models/p_xm1014.mdl", "models/p_m3.mdl"],
    ),
    (
        [-23.0, -8.0, -20.0],
        [23.0, 8.0, 20.0],
        &[
            "models/p_mac10.mdl",
            "models/p_mp5.mdl",
            "models/p_ump45.mdl",
            "models/p_tmp.mdl",
            "models/p_p90.mdl",
        ],
    ),
    (
        [-31.0, -8.0, -21.0],
        [31.0, 12.0, 31.0],
        &[
            "models/p_ak47.mdl",
            "models/p_aug.mdl",
            "models/p_awp.mdl",
            "models/p_g3sg1.mdl",
            "models/p_sg550.mdl",
            "models/p_m4a1.mdl",
            "models/p_scout.mdl",
            "models/p_sg552.mdl",
            "models/p_famas.mdl",
            "models/p_galil.mdl",
        ],
    ),
    (
        [-24.0, -10.0, -20.0],
        [25.0, 10.0, 20.0],
        &["models/p_m249.mdl"],
    ),
    ([-7.0, -7.0, -15.0], [7.0, 7.0, 15.0], &["models/p_c4.mdl"]),
    ([-4.0, -8.0, -3.0], [3.0, 7.0, 3.0], &["models/w_c4.mdl"]),
    (
        [-7.0, -2.0, -18.0],
        [7.0, 2.0, 18.0],
        &[
            "models/p_flashbang.mdl",
            "models/p_hegrenade.mdl",
            "models/p_smokegrenade.mdl",
        ],
    ),
    (
        [-5.0, -5.0, -5.0],
        [5.0, 5.0, 14.0],
        &[
            "models/w_flashbang.mdl",
            "models/w_hegrenade.mdl",
            "models/w_smokegrenade.mdl",
        ],
    ),
    (
        [-7.0, -11.0, -18.0],
        [7.0, 6.0, 18.0],
        &["models/p_knife.mdl"],
    ),
    (
        [-16.0, -8.0, -54.0],
        [16.0, 6.0, 24.0],
        &[
            "models/shield/p_shield_deagle.mdl",
            "models/shield/p_shield_fiveseven.mdl",
            "models/shield/p_shield_flashbang.mdl",
            "models/shield/p_shield_glock18.mdl",
            "models/shield/p_shield_hegrenade.mdl",
            "models/shield/p_shield_knife.mdl",
            "models/shield/p_shield_p228.mdl",
            "models/shield/p_shield_smokegrenade.mdl",
            "models/shield/p_shield_usp.mdl",
        ],
    ),
];

/// The `FORCE_UNMODIFIED` calls of `ClientPrecache`.
fn force_client_files(eng: &mut EngineApi<'_>) {
    let (mins, maxs) = PLAYER_BOUNDS;
    for name in PLAYER_MODELS {
        eng.force_unmodified(name, ForceUnmodified::ModelSpecifyBounds { mins, maxs });
    }
    for name in FORCED_FILES {
        eng.force_unmodified(name, ForceUnmodified::ExactFile);
    }
    for (mins, maxs, names) in FORCED_BOUNDS {
        for name in names {
            eng.force_unmodified(name, ForceUnmodified::ModelSpecifyBounds { mins, maxs });
        }
    }
}

/// The sounds `BotPrecache` precaches (ReGameDLL `game_shared/bot/bot_util.cpp`, vanilla branch,
/// read 2026-11-22; the `REGAMEDLL_FIXES` branch skips them when no bot can run): the vanilla
/// server precaches them for every game, bots or not, after its model `sprites/smoke.spr`.
const BOT_SOUNDS: [&str; 11] = [
    "buttons/bell1.wav",
    "buttons/blip1.wav",
    "buttons/blip2.wav",
    "buttons/button11.wav",
    "buttons/latchunlocked2.wav",
    "buttons/lightswitch2.wav",
    "ambience/quail1.wav",
    "events/tutor_msg.wav",
    "events/enemy_died.wav",
    "events/friend_died.wav",
    "events/task_complete.wav",
];

/// The sounds `CWorld::Precache` precaches before the gibs (`world.cpp`, read 2026-11-22).
const WORLD_SOUNDS_BEFORE_GIBS: [&str; 5] = [
    "common/null.wav",
    "items/suitchargeok1.wav",
    "items/gunpickup2.wav",
    "common/bodydrop3.wav",
    "common/bodydrop4.wav",
];

/// The sounds `CWorld::Precache` precaches after the gibs: the ricochets.
const WORLD_SOUNDS: [&str; 9] = [
    "weapons/ric1.wav",
    "weapons/ric2.wav",
    "weapons/ric3.wav",
    "weapons/ric4.wav",
    "weapons/ric5.wav",
    "weapons/ric_metal-1.wav",
    "weapons/ric_metal-2.wav",
    "weapons/ric_conc-1.wav",
    "weapons/ric_conc-2.wav",
];

/// The light styles `CWorld::Precache` sets: `(index, pattern)`.
const LIGHT_STYLES: [(u8, &str); 14] = [
    (0, "m"),
    (1, "mmnmmommommnonmmonqnmmo"),
    (2, "abcdefghijklmnopqrstuvwxyzyxwvutsrqponmlkjihgfedcba"),
    (3, "mmmmmaaaaammmmmaaaaaabcdefgabcdefg"),
    (4, "mamamamamama"),
    (5, "jklmnopqrstuvwxyzyxwvutsrqponmlkj"),
    (6, "nmonqnmomnmomomno"),
    (7, "mmmaaaabcdefgmmmmaaaammmaamm"),
    (8, "mmmaaammmaaammmabcdefaaaammmmabcdefmmmaaaa"),
    (9, "aaaaaaaazzzzzzzz"),
    (10, "mmamammmmammamamaaamammma"),
    (11, "abcdefghijklmnopqrrqponmlkjihgfedcba"),
    (12, "mmnnmmnnnmmnn"),
    (63, "a"),
];

/// `(int)atof(text)` stored in a `BYTE` member, as the sound keys of doors and buttons are read.
pub(crate) fn atof_byte(text: &str) -> u8 {
    atof(text) as i32 as u8
}

/// C `atof`: the number a string starts with, 0 when it starts with none.
pub(crate) fn atof(text: &str) -> f32 {
    let text = text.trim_start();
    let (mut end, mut point) = (0, false);
    for (i, c) in text.char_indices() {
        let ok = c.is_ascii_digit()
            || (c == '.' && !std::mem::replace(&mut point, true))
            || (i == 0 && (c == '-' || c == '+'));
        if !ok {
            break;
        }
        end = i + 1;
    }
    // The longest prefix that parses: only a sign or a point alone does not.
    (1..=end)
        .rev()
        .find_map(|n| text[..n].parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

fn precache_model(eng: &mut EngineApi<'_>, name: &str) {
    if let Err(err) = eng.precache_model(name) {
        tracing::error!(model = %name, ?err, "model not precached");
    }
}

fn precache_generic(eng: &mut EngineApi<'_>, name: &str) {
    if let Err(err) = eng.precache_generic(name) {
        tracing::error!(generic = %name, ?err, "generic file not precached");
    }
}

fn precache_sound(eng: &mut EngineApi<'_>, name: &str) {
    if let Err(err) = eng.precache_sound(name) {
        tracing::error!(sound = %name, ?err, "sound not precached");
    }
}

/// The end of `CWorld::Spawn` (mp.dll `0x100c2c00`): the briefing of the map, `maps/<mapname>.txt`,
/// or else `maps/default.txt`, is loaded and, when it holds anything, precached as a generic file
/// (the client reads it for the briefing window). Returns its text.
pub(crate) fn precache_briefing(
    eng: &mut EngineApi<'_>,
    briefings: &std::collections::BTreeMap<String, String>,
) -> String {
    let map_file = format!("maps/{}.txt", eng.map_name());
    // The names are lower case, the way `Vfs` keys its files; the file system is not case
    // sensitive for the original.
    if let Some(text) = briefings.get(&map_file.to_ascii_lowercase()) {
        precache_generic(eng, &map_file);
        text.clone()
    } else if let Some(text) = briefings.get("maps/default.txt") {
        precache_generic(eng, "maps/default.txt");
        text.clone()
    } else {
        String::new()
    }
}

/// `SF_WORLD_DARK`, `SF_WORLD_TITLE`, `SF_WORLD_FORCETEAM`: the `spawnflags` the world keys set.
const SF_WORLD_DARK: u32 = 1 << 0;
pub(crate) const SF_WORLD_TITLE: u32 = 1 << 1;
const SF_WORLD_FORCETEAM: u32 = 1 << 2;

/// `worldspawn` (`CWorld`).
#[derive(Clone)]
pub(crate) struct World;

impl World {
    /// `if (atoi(value)) pev->spawnflags |= flag` of `CWorld::KeyValue` (mp.dll `0x100C2150`).
    fn set_flag(eng: &mut EngineApi<'_>, id: EdictId, value: &str, flag: u32) {
        if atoi(value) != 0
            && let Some(v) = eng.ent_mut(id)
        {
            v.spawnflags |= flag;
        }
    }

    /// `CWorld::KeyValue` (mp.dll `0x100C2150`), the keys that concern a server.
    fn key_values(eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) {
        for (key, value) in keys {
            // `parse_entities` gives the keys of a map in small letters.
            match key.to_ascii_lowercase().as_str() {
                "skyname" => eng.set_cvar("sv_skyname", value),
                "waveheight" => {
                    let scale = atof(value) * 0.125;
                    if let Some(v) = eng.ent_mut(id) {
                        v.scale = scale;
                    }
                    eng.set_cvar("sv_wateramp", &scale.to_string());
                }
                "maxrange" => {
                    if let Some(v) = eng.ent_mut(id) {
                        v.speed = atof(value);
                    }
                }
                // `sounds` is the CD track the clients are sent at sign-on (`cdAudioTrack`).
                "sounds" => eng.set_cd_audio_track(atoi(value)),
                // `startdark` (`SF_WORLD_DARK`), `gametitle` (`SF_WORLD_TITLE`) and
                // `defaultteam` (`SF_WORLD_FORCETEAM`) only set their `spawnflags` bit when the
                // value is not 0; `Precache` and the first client data read them.
                "startdark" => Self::set_flag(eng, id, value, SF_WORLD_DARK),
                "gametitle" => Self::set_flag(eng, id, value, SF_WORLD_TITLE),
                "defaultteam" => Self::set_flag(eng, id, value, SF_WORLD_FORCETEAM),
                // `newunit` 1 starts a new unit: `sv_newunit 1`.
                "newunit" if atoi(value) != 0 => eng.set_cvar("sv_newunit", "1"),
                // `chaptertitle` is read by `CsGame::spawn_entity` (it makes an `env_message`);
                // `mapteams` only goes to `pev->team`, which nothing in Counter-Strike reads.
                _ => {}
            }
        }
    }

    /// `CWorld::Precache` without the bots (`BotPrecache`), the sentences and the texture types:
    /// the server settings, the sound entity, the weapons (`WeaponsPrecache`), the player's
    /// (`ClientPrecache`), the common resources and the light styles.
    /// ReGameDLL `world.cpp`, `client.cpp`, read 2026-11-22.
    fn precache(eng: &mut EngineApi<'_>, id: EdictId) {
        eng.set_cvar("sv_gravity", "800");
        eng.set_cvar("sv_maxspeed", "900");
        eng.set_cvar("sv_stepsize", "18");
        eng.set_cvar("sv_rollspeed", "0");
        eng.set_cvar("sv_rollangle", "0");
        eng.set_cvar("room_type", "0");

        // `InstallGameRules` runs `CVoiceGameMgr::Init` (game_shared/voice_gamemgr.cpp), whose first
        // act is to precache the speaker icon; its two user messages (`VoiceMask`, `ReqState`)
        // wait for the voice manager.
        precache_model(eng, "sprites/voiceicon.spr");
        // The sound entity (`GetClassPtr<CCSSoundEnt>` then `Spawn`, world.cpp 299-308, which makes
        // it `SOLID_NOT`), made right after the game rules and before the precaches: an edict
        // with no model that the original keeps, so the map entities that follow have the same
        // numbers. Its think (the sound list of the monsters) is not ported.
        if let Some(sound_ent) = eng.create_entity("soundent")
            && let Some(v) = eng.ent_mut(sound_ent)
        {
            v.solid = SOLID_NOT;
        }
        // `CWorld::Precache` (world.cpp 277-365): `WeaponsPrecache()` comes before
        // `ClientPrecache()`, which comes before `BotPrecache()` and the world's own sounds and
        // gibs, so the weapons' models have the low indices and the third-person ones follow the
        // player models.
        crate::inventory::weapons_precache(eng);
        for name in CLIENT_SOUNDS {
            precache_sound(eng, name);
        }
        for name in PLAYER_MODELS {
            precache_model(eng, name);
        }
        for name in CLIENT_WEAPON_MODELS {
            precache_model(eng, name);
        }
        force_client_files(eng);
        for name in CLIENT_HUD_SOUNDS {
            precache_sound(eng, name);
        }
        // `g_iShadowSprite`, which `InitHUD` sends in `ShadowIdx`.
        precache_model(eng, "sprites/shadow_circle.spr");
        // The end of `ClientPrecache` (client.cpp 4340-4364): the smoke sprites of the bullets
        // (`REGAMEDLL_FIXES`' `gas_puff_01.spr` is not vanilla), the scope textures and the
        // reset of the decals.
        for name in CLIENT_SMOKE_SPRITES {
            precache_model(eng, name);
        }
        for name in CLIENT_GENERIC {
            precache_generic(eng, name);
        }
        eng.precache_event("events/decal_reset.sc");
        // `BotPrecache`, which the original calls whether or not bots are around.
        precache_model(eng, "sprites/smoke.spr");
        for name in BOT_SOUNDS {
            precache_sound(eng, name);
        }
        for name in WORLD_SOUNDS_BEFORE_GIBS {
            precache_sound(eng, name);
        }
        // `sv_language` 1 is German, which has its own gibs.
        if eng.cvar_f32("sv_language") == 1.0 {
            precache_model(eng, "models/germangibs.mdl");
        } else {
            precache_model(eng, "models/hgibs.mdl");
            precache_model(eng, "models/agibs.mdl");
        }
        for name in WORLD_SOUNDS {
            precache_sound(eng, name);
        }
        for (index, pattern) in LIGHT_STYLES {
            eng.light_style(index, pattern);
        }

        let max_range = eng.ent(id).map_or(0.0, |v| v.speed);
        let zmax = if max_range > 0.0 { max_range } else { 4096.0 };
        eng.set_cvar("sv_zmax", &zmax.to_string());
        // `startdark`: `v_dark` 1 fades the clients in from black.
        let dark = eng
            .ent(id)
            .is_some_and(|v| v.spawnflags & SF_WORLD_DARK != 0);
        eng.set_cvar("v_dark", if dark { "1" } else { "0" });
    }
}

impl GameEntity for World {
    fn classname(&self) -> &'static str {
        "worldspawn"
    }

    /// `CWorld::Spawn`: the engine already made the world a `SOLID_BSP`, `MOVETYPE_PUSH` brush
    /// entity with the map model (`SV_SpawnServer`), so this reads the keys and precaches.
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        Self::key_values(eng, id, keys);
        Self::precache(eng, id);
        true
    }
}

/// `info_player_start` (counter-terrorist) and `info_player_deathmatch` (terrorist): a point
/// players spawn at. It has no model and nothing to do; `SelectSpawnPoint` finds it by class.
#[derive(Clone)]
pub(crate) struct InfoPlayer(pub(crate) &'static str);

impl GameEntity for InfoPlayer {
    fn classname(&self) -> &'static str {
        self.0
    }
}

/// `info_target` (`CPointEntity`, ReGameDLL `cbase.cpp`/`world.cpp`, read 2026-11-22): a point
/// with a name and nothing else to do. It is the default target of a `trigger_camera`, which the
/// intro camera looks at ([`crate::intro`]); the entity is kept so the target can be found by
/// its `targetname`.
#[derive(Clone)]
pub(crate) struct InfoTarget;

impl GameEntity for InfoTarget {
    fn classname(&self) -> &'static str {
        "info_target"
    }
}

/// `trigger_camera` (`CTriggerCamera`, mp.dll `Spawn` `0x100B4DF0`, `Use` `0x100B5910`,
/// `FollowTarget` `0x100B2A80`, `Move` `0x100B3DE0`): takes over a player's view for `wait`
/// seconds, looking at its target and moving along its `moveto` corners. The join screen looks
/// through the cameras of the map as well (`crate::intro`), without using them.
#[derive(Debug, Default, Clone)]
pub(crate) struct TriggerCamera {
    /// `m_hPlayer`, `m_hTarget`: whose view it has, and what it looks at.
    player: Option<EdictId>,
    target: Option<EdictId>,
    /// `m_sPath` (`moveto`), and `m_pPath`: the corner it is moving to.
    moveto: String,
    path: Option<EdictId>,
    /// `m_flWait`, `m_flReturnTime`, `m_flStopTime`.
    wait: f32,
    return_time: f32,
    stop_time: f32,
    /// `m_moveDistance`: what is left to the corner.
    move_distance: f32,
    /// `m_targetSpeed`, `m_initialSpeed`, `m_acceleration`, `m_deceleration`.
    target_speed: f32,
    initial_speed: f32,
    acceleration: f32,
    deceleration: f32,
    /// `m_state`.
    on: bool,
}

const SF_CAMERA_PLAYER_POSITION: u32 = 1;
const SF_CAMERA_PLAYER_TARGET: u32 = 2;
const SF_CAMERA_PLAYER_TAKECONTROL: u32 = 4;
/// `SF_CORNER_FIREONCE`: a `path_corner` whose `message` is fired only once.
const SF_CORNER_FIREONCE: u32 = 4;

/// `UTIL_Approach(target, value, speed)`.
fn approach(target: f32, value: f32, speed: f32) -> f32 {
    let delta = target - value;
    if delta > speed {
        value + speed
    } else if delta < -speed {
        value - speed
    } else {
        target
    }
}

/// `GetDelay()` of a corner (`m_flWait`), 0 for anything else.
fn corner_delay(eng: &mut EngineApi<'_>, id: EdictId) -> f32 {
    eng.private_mut::<Box<dyn GameEntity>>(id)
        .and_then(|e| e.path_corner())
        .map_or(0.0, |c| c.wait)
}

impl TriggerCamera {
    /// `CTriggerCamera::Move`.
    fn advance(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let Some(corner) = self.path else {
            return;
        };
        let (now, frametime) = (eng.time() as f32, eng.frametime());
        self.move_distance -= eng.ent(id).map_or(0.0, |v| v.speed) * frametime;
        // "Have we moved enough to reach the target?"
        if self.move_distance <= 0.0 {
            let message = eng
                .private_mut::<Box<dyn GameEntity>>(corner)
                .and_then(|e| e.path_corner())
                .map_or_else(String::new, |c| c.message.clone());
            if !message.is_empty() {
                let (by, toggle) = (Some(id), crate::entity::UseType::Toggle);
                crate::targets::fire_targets(g, eng, &message, by, by, toggle, 0.0);
                if eng
                    .ent(corner)
                    .is_some_and(|v| v.spawnflags & SF_CORNER_FIREONCE != 0)
                    && let Some(c) = eng
                        .private_mut::<Box<dyn GameEntity>>(corner)
                        .and_then(|e| e.path_corner())
                {
                    c.message.clear();
                }
            }
            // "Time to go to the next target".
            let next = eng.ent(corner).map(|v| v.target.clone());
            self.path = next.and_then(|name| crate::targets::find_by_targetname(eng, None, &name));
            let goal = self
                .path
                .and_then(|p| eng.ent(p))
                .map(|p| (p.origin, p.speed));
            if let (Some(p), Some((origin, speed))) = (self.path, goal) {
                if speed != 0.0 {
                    self.target_speed = speed;
                }
                if let Some(v) = eng.ent_mut(id) {
                    let delta = origin - v.origin;
                    self.move_distance = delta.length();
                    v.movedir = crate::bullets::normalize_reciprocal(delta);
                }
                self.stop_time = now + corner_delay(eng, p);
            } else if let Some(v) = eng.ent_mut(id) {
                v.velocity = Vec3::ZERO;
            }
        }
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.speed = if self.stop_time > now {
            approach(0.0, v.speed, self.deceleration * frametime)
        } else {
            approach(self.target_speed, v.speed, self.acceleration * frametime)
        };
        let fraction = 2.0 * frametime;
        v.velocity = v.movedir * v.speed * fraction + v.velocity * (1.0 - fraction);
    }
}

impl GameEntity for TriggerCamera {
    fn classname(&self) -> &'static str {
        "trigger_camera"
    }

    fn is_delay(&self) -> bool {
        true
    }

    /// It is transparent, not `EF_NODRAW`: a client only gets the entity it looks through when
    /// it is sent. It has no model before the first `Use`.
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        for (key, value) in keys {
            match key.as_str() {
                "wait" => self.wait = atof(value),
                "moveto" => self.moveto.clone_from(value),
                "acceleration" => self.acceleration = atof(value),
                "deceleration" => self.deceleration = atof(value),
                "speed" => {
                    if let Some(v) = eng.ent_mut(id) {
                        v.speed = atof(value);
                    }
                }
                _ => {}
            }
        }
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        v.movetype = MOVETYPE_NOCLIP;
        v.solid = SOLID_NOT;
        v.renderamt = 0;
        v.rendermode = RENDER_TRANS_TEXTURE;
        self.initial_speed = v.speed;
        for rate in [&mut self.acceleration, &mut self.deceleration] {
            if *rate == 0.0 {
                *rate = 500.0;
            }
        }
        true
    }

    fn use_(
        &mut self,
        g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: crate::entity::UseType,
        _value: f32,
    ) {
        if !use_type.should_toggle(self.on) {
            return;
        }
        self.on = !self.on;
        let now = eng.time() as f32;
        let user = activator.and_then(|a| player_slot(g, eng, a));
        if !self.on {
            // The next think gives the view back.
            self.return_time = now;
            if let Some(slot) = user {
                crate::player::reset_max_speed(g, eng, slot as u8);
            }
            return;
        }
        // Anything but a player shows it to the first client.
        let first = eng.client_edict(0);
        let Some(player) = user
            .and(activator)
            .or_else(|| player_slot(g, eng, first).map(|_| first))
        else {
            return;
        };
        self.player = Some(player);
        self.return_time = now + self.wait;
        self.target_speed = self.initial_speed;
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        v.speed = self.initial_speed;
        let (flags, target) = (v.spawnflags, v.target.clone());
        self.target = if flags & SF_CAMERA_PLAYER_TARGET != 0 {
            Some(player)
        } else {
            crate::targets::find_by_targetname(eng, None, &target)
        };
        // "Nothing to look at!"
        if self.target.is_none() {
            return;
        }
        let Some(p) = eng.ent_mut(player) else {
            return;
        };
        p.max_speed = 0.001;
        if flags & SF_CAMERA_PLAYER_TAKECONTROL != 0 {
            p.flags |= FL_FROZEN;
        }
        let (eyes, angles, velocity) = (p.origin + p.view_ofs, p.angles, p.velocity);
        let model = p.model.clone();
        self.path = crate::targets::find_by_targetname(eng, None, &self.moveto);
        self.stop_time = now;
        if let Some(path) = self.path {
            let speed = eng.ent(path).map_or(0.0, |v| v.speed);
            if speed != 0.0 {
                self.target_speed = speed;
            }
            self.stop_time += corner_delay(eng, path);
        }
        if flags & SF_CAMERA_PLAYER_POSITION != 0 {
            eng.set_origin(id, eyes);
            if let Some(v) = eng.ent_mut(id) {
                v.angles = Vec3::new(-angles.x, angles.y, 0.0);
                v.velocity = velocity;
            }
        } else if let Some(v) = eng.ent_mut(id) {
            v.velocity = Vec3::ZERO;
        }
        eng.set_view(player, id);
        // "SET_MODEL(ENT(pev), STRING(m_hPlayer->pev->model))": an entity without a model is not
        // sent.
        eng.set_model(id, &model);
        // "follow the player down"
        if let Some(v) = eng.ent_mut(id) {
            v.nextthink = f64::from(now);
        }
        self.move_distance = 0.0;
        self.advance(g, eng, id);
    }

    /// `FollowTarget`, every frame while a player looks through it.
    fn think(&mut self, g: &mut GameState, eng: &mut EngineApi<'_>, id: EdictId) {
        let Some(player) = self.player.filter(|&p| eng.ent(p).is_some()) else {
            return;
        };
        let (now, frametime) = (eng.time() as f32, eng.frametime());
        let goal = self.target.and_then(|t| eng.ent(t)).map(|t| t.origin);
        let Some(goal) = goal.filter(|_| now <= self.return_time) else {
            let alive = eng
                .ent(player)
                .is_some_and(|p| p.deadflag == 0 && p.health > 0.0);
            if alive {
                eng.set_view(player, player);
                if let Some(p) = eng.ent_mut(player) {
                    p.flags &= !FL_FROZEN;
                }
                if let Some(slot) = player_slot(g, eng, player) {
                    crate::player::reset_max_speed(g, eng, slot as u8);
                }
            }
            let toggle = crate::entity::UseType::Toggle;
            crate::targets::use_targets(g, eng, id, Some(id), toggle, 0.0);
            if let Some(v) = eng.ent_mut(id) {
                v.avelocity = Vec3::ZERO;
            }
            self.on = false;
            return;
        };
        let Some(v) = eng.ent_mut(id) else {
            return;
        };
        let mut look = crate::intro::vec_to_angles(goal - v.origin);
        look.x = -look.x;
        if v.angles.y > 360.0 {
            v.angles.y -= 360.0;
        }
        if v.angles.y < 0.0 {
            v.angles.y += 360.0;
        }
        let turn = |from: f32, to: f32| {
            let mut d = to - from;
            if d < -180.0 {
                d += 360.0;
            }
            if d > 180.0 {
                d -= 360.0;
            }
            d * 40.0 * frametime
        };
        v.avelocity.x = turn(v.angles.x, look.x);
        v.avelocity.y = turn(v.angles.y, look.y);
        if v.spawnflags & SF_CAMERA_PLAYER_TAKECONTROL == 0 {
            v.velocity *= 0.8;
            if v.velocity.length() < 10.0 {
                v.velocity = Vec3::ZERO;
            }
        }
        v.nextthink = f64::from(now);
        self.advance(g, eng, id);
    }
}

/// `func_ladder` (`CLadder`, ReGameDLL `triggers.cpp`, read 2026-11-22): a non-solid brush
/// whose `skin` is `CONTENTS_LADDER`, invisible unless `showtriggers` is set. The movement finds
/// it as a moveent of its physents (`SOLID_NOT` with this skin).
#[derive(Clone)]
pub(crate) struct FuncLadder;

impl GameEntity for FuncLadder {
    fn classname(&self) -> &'static str {
        "func_ladder"
    }

    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, _keys: &[(String, String)]) -> bool {
        let showtriggers = eng.cvar_f32("showtriggers") != 0.0;
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        if brush_model_number(&v.model).is_none() {
            return false;
        }
        // `CLadder::Precache`, then `CLadder::Spawn`.
        v.solid = SOLID_NOT;
        v.skin = CONTENTS_LADDER;
        if !showtriggers {
            v.rendermode = RENDER_TRANS_TEXTURE;
            v.renderamt = 0;
        }
        v.effects &= !EF_NODRAW;
        v.movetype = MOVETYPE_PUSH;
        true
    }
}

/// How a [`StaticBrush`] behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BrushKind {
    /// Solid and pushing (`MOVETYPE_PUSH`, `SOLID_BSP`), e.g. `func_wall`.
    Solid,
    /// `func_illusionary`: visible, never solid.
    Illusionary,
}

/// `SetMovedir` (ReGameDLL `subs.cpp`, read 2026-11-22): `movedir` is the direction `angles`
/// point in, with the editor's special cases (0 -1 0) = up and (0 -2 0) = down; then `angles`
/// is zeroed, so the brush is never rotated by the key.
pub(crate) fn set_movedir(v: &mut cs_engine::EntVars) {
    v.movedir = if v.angles == Vec3::new(0.0, -1.0, 0.0) {
        Vec3::Z
    } else if v.angles == Vec3::new(0.0, -2.0, 0.0) {
        -Vec3::Z
    } else {
        cs_pm::pm::math::angle_vectors(v.angles).0
    };
    v.angles = Vec3::ZERO;
}

/// The brush model number `N` of a model named `*N`; `None` for the world (`*0`) and any other
/// name.
pub(crate) fn brush_model_number(model: &str) -> Option<usize> {
    model
        .strip_prefix('*')?
        .parse::<usize>()
        .ok()
        .filter(|&n| n > 0)
}

/// A brush entity that only has to be there for players and bullets to meet: `func_wall`
/// (`CFuncWall::Spawn`), `func_illusionary` (`CFuncIllusionary::Spawn`, ReGameDLL `bmodels.cpp`,
/// read 2026-11-22) and the doors, buttons, platforms, trains, breakables and pushables, which
/// stand still as solid walls until their own tasks.
#[derive(Clone)]
pub(crate) struct StaticBrush {
    class: &'static str,
    kind: BrushKind,
}

impl StaticBrush {
    pub(crate) fn new(class: &'static str, kind: BrushKind) -> Self {
        Self { class, kind }
    }
}

impl GameEntity for StaticBrush {
    fn classname(&self) -> &'static str {
        self.class
    }

    /// Every brush class but `func_wall` (a plain `CBaseEntity`) is a `CBaseToggle`.
    fn is_delay(&self) -> bool {
        self.class != "func_wall" && self.class != "func_monsterclip"
    }

    /// An entry without a `*N` brush model is refused: there is nothing to collide with.
    fn spawn(&mut self, eng: &mut EngineApi<'_>, id: EdictId, keys: &[(String, String)]) -> bool {
        let (class, kind) = (self.class, self.kind);
        let showtriggers = eng.cvar_f32("showtriggers") != 0.0;
        let Some(v) = eng.ent_mut(id) else {
            return false;
        };
        if brush_model_number(&v.model).is_none() {
            return false;
        }
        v.velocity = Vec3::ZERO;
        match kind {
            BrushKind::Solid => {
                v.movetype = MOVETYPE_PUSH;
                v.solid = SOLID_BSP;
                if class == "func_wall" || class == "func_monsterclip" {
                    // "If it can't move/go away, it's really part of the world".
                    v.angles = Vec3::ZERO;
                    v.flags |= FL_WORLDBRUSH;
                }
            }
            BrushKind::Illusionary => {
                // `CFuncIllusionary::KeyValue`: `skin` is the contents of the brush (the maps
                // give -1, `CONTENTS_EMPTY`), which the entity state carries.
                if let Some((_, value)) = keys.iter().rev().find(|(k, _)| k == "skin") {
                    v.skin = crate::menus::atoi(value)
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX))
                        as i16;
                }
                v.angles = Vec3::ZERO;
                v.movetype = MOVETYPE_NONE;
                v.solid = SOLID_NOT;
            }
        }
        if class == "func_monsterclip" {
            // `CFuncMonsterClip::Spawn`: invisible unless `showtriggers`, and a wall only
            // monsters (and hostages) cannot walk through.
            v.flags |= cs_engine::consts::FL_MONSTERCLIP;
            if !showtriggers {
                v.effects |= EF_NODRAW;
            }
        }
        // The engine linked the entity when it set the model, which was before it became
        // solid: link it again for the traces to see it.
        eng.link_entity(id, false);
        true
    }

    fn use_(
        &mut self,
        _g: &mut GameState,
        eng: &mut EngineApi<'_>,
        id: EdictId,
        _activator: Option<EdictId>,
        _caller: Option<EdictId>,
        use_type: crate::entity::UseType,
        _value: f32,
    ) {
        // `CFuncWall::Use` (mp.dll `0x1005AB00`): `if (ShouldToggle(useType, (int)pev->frame))
        // pev->frame = 1 - pev->frame`. `func_monsterclip` inherits it; `func_illusionary` (a
        // `CBaseToggle`) has no use.
        if self.kind != BrushKind::Solid {
            return;
        }
        if let Some(v) = eng.ent_mut(id)
            && use_type.should_toggle(v.frame as i32 != 0)
        {
            v.frame = 1.0 - v.frame;
        }
    }
}

/// `Materials` of `func_break.h` (ReGameDLL, read 2026-11-22): `matGlass` is the default of a
/// `func_breakable` whose map gives no `material`.
const MAT_GLASS: i32 = 0;
const MAT_WOOD: i32 = 1;
const MAT_METAL: i32 = 2;
const MAT_FLESH: i32 = 3;
const MAT_CINDER_BLOCK: i32 = 4;
const MAT_CEILING_TILE: i32 = 5;
const MAT_COMPUTER: i32 = 6;
const MAT_UNBREAKABLE_GLASS: i32 = 7;
const MAT_ROCKS: i32 = 8;
/// `matLastMaterial`.
const MAT_LAST: i32 = 10;

/// `CBreakable::KeyValue` (the keys `material` and `gibmodel`) and `CBreakable::Precache`
/// (`func_break.cpp`, read 2026-11-22): the gibs and sounds of the material, the sounds
/// `MaterialSoundPrecache` adds, and the model of the gibs the map names (`gibmodel`, which
/// replaces the material's). A `material` out of range is wood. Not ported: the object a
/// breakable spawns (`spawnobject`), which is a Half-Life item the game does not have.
pub(crate) fn breakable_precache(
    eng: &mut EngineApi<'_>,
    keys: &[(String, String)],
) -> (i32, Option<String>) {
    let mut material = MAT_GLASS;
    let mut gib_model: Option<&str> = None;
    for (key, value) in keys {
        match key.as_str() {
            "material" => {
                let m = crate::menus::atoi(value);
                material = if (0..MAT_LAST).contains(&m) {
                    m
                } else {
                    MAT_WOOD
                };
            }
            "gibmodel" => gib_model = Some(value),
            _ => {}
        }
    }
    let (default_gib, busts): (Option<&str>, &[&str]) = match material {
        MAT_WOOD => (
            Some("models/woodgibs.mdl"),
            &["debris/bustcrate1.wav", "debris/bustcrate2.wav"],
        ),
        MAT_FLESH => (
            Some("models/fleshgibs.mdl"),
            &["debris/bustflesh1.wav", "debris/bustflesh2.wav"],
        ),
        MAT_COMPUTER => (
            Some("models/computergibs.mdl"),
            // The sparks come first, then the metal bursts.
            &[
                "buttons/spark5.wav",
                "buttons/spark6.wav",
                "debris/bustmetal1.wav",
                "debris/bustmetal2.wav",
            ],
        ),
        MAT_GLASS | MAT_UNBREAKABLE_GLASS => (
            Some("models/glassgibs.mdl"),
            &["debris/bustglass1.wav", "debris/bustglass2.wav"],
        ),
        MAT_METAL => (
            Some("models/metalplategibs.mdl"),
            &["debris/bustmetal1.wav", "debris/bustmetal2.wav"],
        ),
        MAT_CINDER_BLOCK => (
            Some("models/cindergibs.mdl"),
            &["debris/bustconcrete1.wav", "debris/bustconcrete2.wav"],
        ),
        MAT_ROCKS => (
            Some("models/rockgibs.mdl"),
            &["debris/bustconcrete1.wav", "debris/bustconcrete2.wav"],
        ),
        MAT_CEILING_TILE => (Some("models/ceilinggibs.mdl"), &["debris/bustceiling.wav"]),
        _ => (None, &[]),
    };
    for sound in busts {
        precache_sound(eng, sound);
    }
    // `MaterialSoundPrecache`: the sounds the material makes when hurt.
    let hurt: &[&str] = match material {
        MAT_WOOD => &["debris/wood1.wav", "debris/wood2.wav", "debris/wood3.wav"],
        MAT_FLESH => &[
            "debris/flesh1.wav",
            "debris/flesh2.wav",
            "debris/flesh3.wav",
            "debris/flesh5.wav",
            "debris/flesh6.wav",
            "debris/flesh7.wav",
        ],
        MAT_GLASS | MAT_COMPUTER | MAT_UNBREAKABLE_GLASS => &[
            "debris/glass1.wav",
            "debris/glass2.wav",
            "debris/glass3.wav",
        ],
        MAT_METAL => &[
            "debris/metal1.wav",
            "debris/metal2.wav",
            "debris/metal3.wav",
        ],
        MAT_CINDER_BLOCK | MAT_ROCKS => &[
            "debris/concrete1.wav",
            "debris/concrete2.wav",
            "debris/concrete3.wav",
        ],
        _ => &[],
    };
    for sound in hurt {
        precache_sound(eng, sound);
    }
    // `if (m_iszGibModel) pGibName = STRING(m_iszGibModel)`: the map's model wins over the
    // material's. Assumption: the maps give no empty `gibmodel`.
    let chosen = gib_model.or(default_gib).map(str::to_string);
    if let Some(name) = &chosen {
        precache_model(eng, name);
    }
    (material, chosen)
}

/// The players other than `player` within `radius` of `spot`, alive or dead.
fn players_near(eng: &EngineApi<'_>, player: EdictId, spot: EdictId, radius: f32) -> Vec<EdictId> {
    let Some(origin) = eng.ent(spot).map(|v| v.origin) else {
        return Vec::new();
    };
    eng.entities_in_sphere(origin, radius)
        .into_iter()
        .filter(|&e| e != player && eng.ent(e).is_some_and(|v| v.flags & FL_CLIENT != 0))
        .collect()
}

/// Whether `spot` can be used by `player`: no other player, alive or dead, within `radius` of
/// it (`IsSpawnPointValid`, ReGameDLL `player.cpp`, read 2026-11-22, the vanilla branch: the
/// `REGAMEDLL_FIXES` build skips dead players, the target build does not; `IsTriggered` is
/// always true for a spawn point).
fn is_spawn_point_valid(eng: &EngineApi<'_>, player: EdictId, spot: EdictId, radius: f32) -> bool {
    players_near(eng, player, spot, radius).is_empty()
}

/// The telefrag of `SelectSpawnSpot`: every spawn point is taken, so each player standing at
/// `spot` (other than `player`) takes 200 generic damage from the world
/// (`TakeDamage(VARS(eoNullEntity), VARS(eoNullEntity), 200, DMG_GENERIC)`), which kills them.
/// An edict flagged as a client that is no player of the game is left alone.
fn kill_spawn_occupants(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    player: EdictId,
    spot: EdictId,
) {
    let victims = players_near(eng, player, spot, MAX_PLAYER_USE_RADIUS);
    if !victims.is_empty() {
        tracing::debug!(
            ?victims,
            "every spawn point is taken: the occupants of the first one die"
        );
    }
    for victim in victims {
        if let Some(slot) = player_slot(g, eng, victim) {
            take_damage(g, eng, slot as u8, None, None, 200.0, dmg::GENERIC);
        }
    }
}

/// `UTIL_FindEntityByClassname` of mp.dll for a class it keeps in its list by name (`0x100b8501`):
/// the first one with a higher edict number than `after`. When there is none, `None` only if
/// `after` is the last of the class itself; an `after` of another class gives the last one again.
///
/// `last_ct_spawn` is of another class once a player without a team has taken the first
/// `info_player_deathmatch`. Where the map file has the counter-terrorists' points first (cs_italy),
/// the next one searched for is therefore their last, not their first.
fn find_spawn_after(
    eng: &EngineApi<'_>,
    after: Option<EdictId>,
    classname: &str,
) -> Option<EdictId> {
    let found = eng.find_by_classname(after, classname);
    if found.is_some() || after.is_none() {
        return found;
    }
    let mut last = eng.find_by_classname(None, classname)?;
    while let Some(next) = eng.find_by_classname(Some(last), classname) {
        last = next;
    }
    (Some(last) != after).then_some(last)
}

/// `CBasePlayer::SelectSpawnSpot`: from the spawn point after `last` of class `classname`
/// (wrapping round to the first), the first one that is free and not at the origin. When every
/// point is taken the point the search started from is used, after its occupants were killed
/// ([`kill_spawn_occupants`]). `None` when the map has no point of that class. (ReGameDLL
/// `player.cpp`, read 2026-11-22.)
fn select_spawn_spot(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    player: EdictId,
    classname: &str,
    last: Option<EdictId>,
    kill_occupants: bool,
) -> Option<EdictId> {
    let mut spot = find_spawn_after(eng, last, classname);
    if spot.is_none() {
        spot = eng.find_by_classname(None, classname);
    }
    let first = spot;
    // The search cannot take more steps than there are entities, plus the wrap.
    let mut budget = eng.entity_ids().len() + 2;
    loop {
        if let Some(candidate) = spot
            && is_spawn_point_valid(eng, player, candidate, MAX_PLAYER_USE_RADIUS)
            && eng.ent(candidate).is_some_and(|v| v.origin != Vec3::ZERO)
        {
            return Some(candidate);
        }
        spot = eng.find_by_classname(spot, classname);
        budget -= 1;
        if spot == first || budget == 0 {
            break;
        }
    }
    if let Some(first) = first
        && kill_occupants
    {
        kill_spawn_occupants(g, eng, player, first);
    }
    first
}

/// `CBasePlayer::EntSelectSpawnPoint` for a deathmatch game: the spawn point `team` spawns
/// at, counter-terrorists at `info_player_start` and terrorists at `info_player_deathmatch`,
/// each team cycling through its points. When the team's class has no point it falls back to
/// the first `info_player_deathmatch`. Either way the point becomes the team's last one
/// (`ReturnSpot`). `None` when the map has no spawn point at all ("PutClientInServer: no
/// info_player_start on level"). (ReGameDLL `player.cpp`, read 2026-11-22.)
pub fn select_spawn_point(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    player: EdictId,
    team: SpawnTeam,
) -> Option<EdictId> {
    select_spawn_point_with(g, eng, player, team, true)
}

/// `CBasePlayer::EntSelectSpawnPoint` VIP branch (`player.cpp` 5668-5679): selects the first
/// `info_vip_start`, falling back to CT spawn points (`info_player_start`) if none exists.
pub fn select_vip_spawn_point(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    player: EdictId,
) -> Option<EdictId> {
    if let Some(spot) = eng.find_by_classname(None, VIP_SPAWN_CLASS) {
        g.last_ct_spawn = Some(spot);
        return Some(spot);
    }
    select_spawn_point(g, eng, player, SpawnTeam::CounterTerrorist)
}

/// [`select_spawn_point`] for a player that only joins (`ClientPutInServer` looks for the
/// counter-terrorists' spot to stand at): the same choice, and the point still becomes the
/// team's last one, but when every point is taken nobody is killed (the vanilla join path
/// would telefrag; a spectating newcomer has no business doing that).
pub fn select_join_spawn_point(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    player: EdictId,
    team: SpawnTeam,
) -> Option<EdictId> {
    select_spawn_point_with(g, eng, player, team, false)
}

/// `CBasePlayer::EntSelectSpawnPoint` for a player on no team (a spectator, or one that has not
/// picked): neither the counter-terrorists' nor the terrorists' branch applies, so it is the
/// first `info_player_deathmatch`, which `ReturnSpot` records as the counter-terrorists' last
/// spawn point (the player is not a terrorist). (ReGameDLL `player.cpp`, read 2026-11-22.)
fn select_no_team_spawn_point(g: &mut GameState, eng: &EngineApi<'_>) -> Option<EdictId> {
    let spot = eng.find_by_classname(None, T_SPAWN_CLASS);
    match spot {
        Some(spot) => g.last_ct_spawn = Some(spot),
        None => tracing::error!("PutClientInServer: no info_player_start on level"),
    }
    spot
}

/// `CHalfLifeMultiplay::GetPlayerSpawnSpot` for the player of `slot` (ReGameDLL `gamerules.cpp`
/// and `multiplay_gamerules.cpp`, read 2026-11-22): picks the spawn point of the player's team
/// as it is now (`EntSelectSpawnPoint`, which kills the players standing on every point when
/// all are taken) and puts the player there: origin one unit above the point, the view angles,
/// velocity and punch zero, the angles the point's, `fixangle` 1. Returns the point's own origin
/// and angles (the world's, zero, when the map has no point). The `target` of the point is
/// not fired: there are no trigger entities yet.
pub(crate) fn get_player_spawn_spot(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: u8,
) -> (Vec3, Vec3) {
    let id = eng.client_edict(slot);
    let (team, is_vip) = g
        .players
        .get(usize::from(slot))
        .and_then(Option::as_ref)
        .map_or((None, false), |p| (Some(p.team), p.is_vip));
    let spot = if is_vip {
        select_vip_spawn_point(g, eng, id)
    } else {
        match team.and_then(|t| t.spawn_team()) {
            Some(spawn_team) => select_spawn_point(g, eng, id, spawn_team),
            None => select_no_team_spawn_point(g, eng),
        }
    };
    let (origin, angles) = spot
        .and_then(|s| eng.ent(s))
        .map_or((Vec3::ZERO, Vec3::ZERO), |v| (v.origin, v.angles));
    let placed = origin + Vec3::new(0.0, 0.0, 1.0);
    if let Some(v) = eng.ent_mut(id) {
        v.origin = placed;
        v.v_angle = Vec3::ZERO;
        v.velocity = Vec3::ZERO;
        v.angles = angles;
        v.punchangle = Vec3::ZERO;
        v.fixangle = 1;
    }
    eng.set_origin(id, placed);
    (origin, angles)
}

fn select_spawn_point_with(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    player: EdictId,
    team: SpawnTeam,
    kill_occupants: bool,
) -> Option<EdictId> {
    let (class, last) = match team {
        SpawnTeam::CounterTerrorist => (CT_SPAWN_CLASS, g.last_ct_spawn),
        SpawnTeam::Terrorist => (T_SPAWN_CLASS, g.last_t_spawn),
    };
    let spot = select_spawn_spot(g, eng, player, class, last, kill_occupants)
        .or_else(|| eng.find_by_classname(None, T_SPAWN_CLASS));
    let last = match team {
        SpawnTeam::CounterTerrorist => &mut g.last_ct_spawn,
        SpawnTeam::Terrorist => &mut g.last_t_spawn,
    };
    match spot {
        Some(spot) => *last = Some(spot),
        None => tracing::error!("PutClientInServer: no info_player_start on level"),
    }
    spot
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A demo pack model outside these limits would throw the player out of the own local game.
    #[test]
    fn the_models_of_the_demo_pack_fit_the_limits_of_mp_consistency() {
        let files: std::collections::HashMap<String, Vec<u8>> =
            cs_assets::demo_pack::build_instant_demo_pack()
                .files
                .into_iter()
                .collect();
        let players = (PLAYER_BOUNDS.0, PLAYER_BOUNDS.1, &PLAYER_MODELS[..]);
        let mut checked = 0;
        let mut wrong = Vec::new();
        for (mins, maxs, names) in FORCED_BOUNDS.into_iter().chain([players]) {
            for name in names {
                let Some(bytes) = files.get(*name) else {
                    continue;
                };
                checked += 1;
                let (lo, hi) = cs_assets::mdl::studio_bounds(bytes)
                    .unwrap_or_else(|| panic!("{name}: no bounds"));
                if (0..3).any(|a| lo[a] < mins[a] || hi[a] > maxs[a]) {
                    wrong.push(format!("{name}: {lo:?} {hi:?}, limits {mins:?} {maxs:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        assert_eq!(checked, 52, "models of the list in the pack");
    }

    #[test]
    fn atof_reads_the_leading_number() {
        assert_eq!(atof("2.5"), 2.5);
        assert_eq!(atof("  -3"), -3.0);
        assert_eq!(atof("1.2.3"), 1.2);
        assert_eq!(atof("abc"), 0.0);
        assert_eq!(atof(""), 0.0);
        assert_eq!(atof("16 sky"), 16.0);
        assert_eq!(atof("1x"), 1.0);
        assert_eq!(atof("-.5."), -0.5);
        assert_eq!(atof("-."), 0.0);
        // A map may have a value as long as it likes.
        let long = format!("1.{}.{}", "0".repeat(300_000), "1".repeat(300_000));
        let start = std::time::Instant::now();
        assert_eq!(atof(&long), 1.0);
        assert!(start.elapsed().as_secs() < 5);
    }

    #[test]
    fn brush_models_are_numbered_from_one() {
        assert_eq!(brush_model_number("*12"), Some(12));
        assert_eq!(brush_model_number("*0"), None);
        assert_eq!(brush_model_number("maps/x.bsp"), None);
        assert_eq!(brush_model_number("*x"), None);
    }

    /// Every sample the movement tables can play (`cs_pm::pm::all_sample_names`: the step
    /// families and the wade sounds) and the ones `WaterMove` plays (the gasp and the swim
    /// sounds) are in the precache list (`ClientPrecache`); a new family fails the test.
    #[test]
    fn every_sample_the_pm_tables_can_produce_is_precached() {
        let mut wanted = cs_pm::pm::all_sample_names();
        assert!(wanted.len() >= 40, "{wanted:?}");
        for n in 1..=4 {
            wanted.push(format!("player/pl_swim{n}.wav"));
        }
        let missing: Vec<_> = wanted
            .iter()
            .filter(|w| !CLIENT_SOUNDS.contains(&w.as_str()))
            .collect();
        assert!(missing.is_empty(), "not precached: {missing:?}");
    }
}
