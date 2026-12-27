//! Stable ABI v2 enums (`HookId`, `HookPhase`, `HookAction`), mutable ReAPI-style hook context
//! structs, client HUD draw commands, and compact auto-download wire packets carried over custom
//! user messages.
//!
//! Clean-room design referencing ReAPI / ReGameDLL_CS hook semantics (`reapi_gamedll_const.inc`,
//! `regamedll/dlls/player.cpp`, `client.cpp`, `multiplay_gamerules.cpp`, read 2026-11-26) under
//! GPL-3.0-or-later.

use serde::{Deserialize, Serialize};

/// Reserved custom usermsg carrying one client-side mod descriptor per sign-on entry.
pub const USERMSG_MOD_MANIFEST: &str = "CsModManifest";
/// Reserved custom usermsg carrying a single chunk (`<= MOD_CHUNK_MAX_DATA` bytes) of a client mod.
pub const USERMSG_MOD_CHUNK: &str = "CsModChunk";
/// General-purpose mod custom event usermsg prefixable by server mods.
pub const USERMSG_MOD_EVENT: &str = "CsModEvent";
/// Client-to-server reliable stringcmd requesting the next chunk (`csmod_req <idx> <offset>`).
pub const CMD_MOD_REQUEST: &str = "csmod_req";
/// Maximum data payload bytes per `CsModChunk` message (fits comfortably inside 255-byte usermsg limit).
pub const MOD_CHUNK_MAX_DATA: usize = 180;

/// Which execution side(s) a mod targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModSide {
    Server,
    Client,
    Both,
}

impl ModSide {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "server" => Some(Self::Server),
            "client" => Some(Self::Client),
            "both" => Some(Self::Both),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Client => "client",
            Self::Both => "both",
        }
    }

    pub fn has_server(self) -> bool {
        matches!(self, Self::Server | Self::Both)
    }

    pub fn has_client(self) -> bool {
        matches!(self, Self::Client | Self::Both)
    }
}

/// Phase within a pre/post hook chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u32)]
pub enum HookPhase {
    Pre = 0,
    Post = 1,
}

impl HookPhase {
    pub fn from_i32(v: i32) -> Option<Self> {
        match v {
            0 => Some(Self::Pre),
            1 => Some(Self::Post),
            _ => None,
        }
    }
}

/// Control-flow directive returned by a mod hook invocation (`ReAPI`-style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(i32)]
pub enum HookAction {
    /// Continue invoking remaining hooks and the underlying inner handler.
    Continue = 0,
    /// Mark handled, continue chain and invoke inner handler.
    Handled = 1,
    /// Replace return value/override args, continue chain and invoke inner handler.
    Override = 2,
    /// Cancel inner handler (skip base `GameDll` or `EngineApi` execution).
    Supercede = 3,
}

impl HookAction {
    pub fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Handled,
            2 => Self::Override,
            3 => Self::Supercede,
            _ => Self::Continue,
        }
    }
}

/// The one list of the hooks: number and name of each.
macro_rules! hook_ids {
    ($($(#[$doc:meta])* $hook:ident = $id:literal, $name:literal;)*) => {
        /// Every hook point across `GameDll`, ReAPI CS 1.6 gameplay lifecycle, and `EngineApi`.
        ///
        /// All ABI v1 discriminants (`1..=18`, `30..=31`, `100..=107`) are preserved verbatim for
        /// backwards compatibility with v1 `.wasm` mods.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[repr(u32)]
        pub enum HookId {
            $($(#[$doc])* $hook = $id,)*
        }

        impl HookId {
            pub const ALL: &'static [Self] = &[$(Self::$hook,)*];

            pub fn from_u32(v: u32) -> Option<Self> {
                match v {
                    $($id => Some(Self::$hook),)*
                    _ => None,
                }
            }

            pub fn as_name(self) -> &'static str {
                match self {
                    $(Self::$hook => $name,)*
                }
            }
        }
    };
}

hook_ids! {
    // GameDll hooks (v1)
    ServerActivate = 1, "server_activate";
    ServerDeactivate = 2, "server_deactivate";
    SpawnEntity = 3, "spawn_entity";
    ClientConnect = 4, "client_connect";
    ClientPutInServer = 5, "client_put_in_server";
    ClientDisconnect = 6, "client_disconnect";
    ClientCommand = 7, "client_command";
    ClientUserinfoChanged = 8, "client_userinfo_changed";
    RunUsercmd = 9, "run_usercmd";
    PostUsercmd = 10, "post_usercmd";
    StartFrame = 11, "start_frame";
    Think = 12, "think";
    Touch = 13, "touch";
    Blocked = 14, "blocked";
    UpdateClientData = 15, "update_client_data";
    GetWeaponData = 16, "get_weapon_data";
    ServerCommand = 17, "server_command";
    AddToFullPack = 18, "add_to_full_pack";
    /// The keys of an entity of the map, before it spawns.
    MapKeyValues = 19, "map_key_values";
    /// The Steam id of a player is known.
    ClientAuthorized = 20, "client_authorized";
    /// A client answers what one of its cvars is.
    ClientCvarValue = 21, "client_cvar_value";
    /// A cvar of the server has another value than in the last frame.
    CvarChanged = 22, "cvar_changed";
    /// A line of the server log.
    LogEvent = 23, "log_event";
    /// A message of the game to its clients.
    UserMessage = 24, "user_message";
    /// A player or an entity uses an entity.
    EntityUse = 25, "entity_use";
    /// The game gives an entity its model.
    SetModel = 26, "set_model";
    // Gameplay hooks (v1 + v2 ReAPI)
    PlayerDeath = 30, "player_death";
    RoundStart = 31, "round_start";
    PlayerSpawn = 32, "player_spawn";
    PlayerTakeDamage = 33, "player_take_damage";
    PlayerKilled = 34, "player_killed";
    PlayerPreThink = 35, "player_pre_think";
    PlayerPostThink = 36, "player_post_think";
    PlayerJump = 37, "player_jump";
    PlayersShouldCollide = 38, "players_should_collide";
    CanBuyItem = 39, "can_buy_item";
    CanHavePlayerItem = 40, "can_have_player_item";
    WeaponDeploy = 41, "weapon_deploy";
    WeaponPrimaryAttack = 42, "weapon_primary_attack";
    WeaponReload = 43, "weapon_reload";
    PlayerSay = 44, "player_say";
    MenuSelect = 45, "menu_select";
    FreezeTimeEnd = 46, "freeze_time_end";
    RoundEnd = 47, "round_end";
    BombPlanting = 48, "bomb_planting";
    BombPlanted = 49, "bomb_planted";
    BombDefusing = 50, "bomb_defusing";
    BombDefused = 51, "bomb_defused";
    BombExploded = 52, "bomb_exploded";
    HostageTouched = 53, "hostage_touched";
    HostageRescued = 54, "hostage_rescued";
    GrenadeThrow = 55, "grenade_throw";
    /// A hit of a player, before armour and hit group count.
    PlayerTraceAttack = 56, "player_trace_attack";
    /// Every command of a living player: how it ducks.
    PlayerDuck = 57, "player_duck";
    /// The speed of a player is worked out again.
    PlayerResetMaxSpeed = 58, "player_reset_max_speed";
    /// A player is about to spawn for a new round.
    PlayerRespawn = 59, "player_respawn";
    WeaponSecondaryAttack = 60, "weapon_secondary_attack";
    WeaponIdle = 61, "weapon_idle";
    WeaponHolster = 62, "weapon_holster";
    /// A weapon shows an animation in the hands of its owner.
    WeaponAnimation = 63, "weapon_animation";
    /// A living player asks for an item, before anything is checked.
    BuyAttempt = 64, "buy_attempt";
    /// The game looks whether the round is won.
    RoundEndCheck = 65, "round_end_check";
    /// A player is in another team.
    TeamChange = 66, "team_change";
    /// The game chooses where a player spawns.
    SpawnPoint = 67, "spawn_point";
    /// A weapon lies on the ground in its box, which has its model.
    WeaponBoxDropped = 68, "weapon_box_dropped";
    /// Something that is not a player takes damage, or would if the game hurt such entities.
    EntityTakeDamage = 69, "entity_take_damage";
    /// A bullet hit something, before that has an effect.
    Bullet = 70, "bullet";
    /// The game went back in time, by so many seconds.
    Rewound = 71, "rewound";
    /// The flash of a grenade is about to blind a player.
    PlayerBlind = 72, "player_blind";
    /// The server lets clients hear a sound of an entity, for the game or for a plugin.
    EntitySound = 73, "entity_sound";
    // EngineApi hooks (v1)
    EngEmitSound = 100, "eng_emit_sound";
    EngSendUserMsg = 101, "eng_send_usermsg";
    EngClientPrint = 102, "eng_client_print";
    EngCenterPrint = 103, "eng_center_print";
    EngCreateEntity = 104, "eng_create_entity";
    EngRemoveEntity = 105, "eng_remove_entity";
    EngKick = 106, "eng_kick";
    EngChangeLevel = 107, "eng_change_level";
}

impl HookId {
    pub fn from_i32(v: i32) -> Option<Self> {
        Self::from_u32(u32::try_from(v).ok()?)
    }

    /// Case and underscores do not count.
    pub fn from_name(name: &str) -> Option<Self> {
        let plain = |s: &str| s.trim().replace('_', "").to_ascii_lowercase();
        let name = plain(name);
        match name.as_str() {
            "takedamage" => return Some(Self::PlayerTakeDamage),
            "shouldcollide" => return Some(Self::PlayersShouldCollide),
            _ => {}
        }
        let mut all = Self::ALL.iter().copied();
        all.find(|hook| plain(hook.as_name()) == name)
    }

    /// Whether the server calls this hook in this phase. A plugin that asks for another one is told.
    pub fn is_called(self, phase: HookPhase) -> bool {
        match self {
            // The number is taken; the event is not told yet.
            Self::ClientAuthorized
            | Self::ClientCvarValue
            | Self::CvarChanged
            | Self::LogEvent
            | Self::PlayerDeath
            | Self::Rewound
            | Self::TeamChange
            | Self::WeaponBoxDropped => phase == HookPhase::Post,
            Self::BuyAttempt
            | Self::EngCenterPrint
            | Self::EngChangeLevel
            | Self::EngClientPrint
            | Self::EngEmitSound
            | Self::EngKick
            | Self::EngRemoveEntity
            | Self::EngSendUserMsg
            | Self::MapKeyValues
            | Self::PlayerBlind
            | Self::PlayersShouldCollide
            | Self::RoundEndCheck
            | Self::SpawnPoint
            | Self::Bullet => phase == HookPhase::Pre,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------------------
// ABI v2 Mutable Hook Context Structs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSpawnCtx {
    pub slot: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerTakeDamageCtx {
    pub victim: u8,
    pub inflictor: u16,
    pub attacker: Option<u8>,
    pub damage: f32,
    pub damage_bits: u32,
    pub hitgroup: u8,
    pub weapon_id: u8,
    pub team_attack: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerKilledCtx {
    pub victim: u8,
    pub killer: Option<u8>,
    pub weapon_name: String,
    pub weapon_id: u8,
    pub hitgroup: u8,
    pub headshot: bool,
    pub team_kill: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerPreThinkCtx {
    pub slot: u8,
    pub buttons: u16,
    pub oldbuttons: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerPostThinkCtx {
    pub slot: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerJumpCtx {
    pub slot: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayersShouldCollideCtx {
    pub slot_a: u8,
    pub slot_b: u8,
    pub should_collide: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanBuyItemCtx {
    pub slot: u8,
    /// `WeaponId` (`1..=30`, `99` shield) or equipment code (`101`=Kevlar, `102`=VestHelm, `106`=NVG, `107`=Defuser).
    pub item_id: u8,
    pub price: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanHavePlayerItemCtx {
    pub slot: u8,
    pub weapon_id: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeaponEventCtx {
    pub slot: u8,
    pub weapon_id: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSayCtx {
    pub slot: u8,
    pub team_only: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuSelectCtx {
    pub slot: u8,
    pub menu_id: u32,
    pub item_index: usize,
    pub info: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundStartCtx {
    /// The round that starts: 1 for the first of a match, the same in both phases.
    pub round_num: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundEndCtx {
    /// `0` = Draw, `1` = Terrorists, `2` = Counter-Terrorists.
    pub winner: u8,
    /// Reason code (1 = TargetBombed, 2 = VipEscaped, 3 = VipAssassinated, 4 = TerroristsEscaped,
    /// 5 = CtsPreventEscape, 6 = EscapingTerroristsNeutralized, 7 = BombDefused, 8 = CtsWin,
    /// 9 = TerroristsWin, 10 = RoundDraw, 11 = AllHostagesRescued, 12 = TargetSaved,
    /// 13 = HostagesNotRescued, 14 = TerroristsNotEscaped, 15 = VipNotEscaped, 16 = GameCommencing).
    pub reason: u8,
    pub bonus: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BombEventCtx {
    pub slot: Option<u8>,
    pub origin: [f32; 3],
    pub has_kit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostageEventCtx {
    pub slot: u8,
    pub ent_index: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrenadeThrowCtx {
    pub slot: u8,
    pub weapon_id: u8,
    pub ent_index: u16,
}

/// Immediate-mode HUD draw command emitted by a sandboxed client WASM mod (`0..=1` normalized
/// screen coordinates).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HudDrawCmd {
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rgba: [u8; 4],
    },
    Text {
        x: f32,
        y: f32,
        size: f32,
        rgba: [u8; 4],
        text: String,
    },
    ProgressBar {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fraction: f32,
        rgba: [u8; 4],
    },
    Panel {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rgba: [u8; 4],
        title: String,
    },
}

/// Client mod descriptor advertised in `CsModManifest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientModEntry {
    pub id: String,
    pub version: String,
    pub sha256_hex: String,
    pub byte_len: u32,
    pub permissions_mask: u32,
}

/// Decoded `CsModManifest` payload (fits inside a 255-byte variable-length `UserMsg`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModManifestPacket {
    pub mod_index: u8,
    pub total_mods: u8,
    pub entry: ClientModEntry,
}

/// Validates a manifest version string carried over the wire (ASCII semver-safe charset,
/// rejecting TOML/control metacharacters such as newlines, quotes, `=`, `[`, `]`).
pub fn is_valid_manifest_version(ver: &str) -> bool {
    !ver.is_empty()
        && ver.len() <= 24
        && ver
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}

/// Validates a 64-character ASCII hexadecimal SHA-256 digest string.
pub fn is_valid_sha256_hex(sha: &str) -> bool {
    sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

impl ModManifestPacket {
    pub fn encode(&self) -> Option<Vec<u8>> {
        if !crate::manifest::is_valid_id(&self.entry.id)
            || !is_valid_manifest_version(&self.entry.version)
            || !is_valid_sha256_hex(&self.entry.sha256_hex)
        {
            return None;
        }
        let id = self.entry.id.as_bytes();
        let ver = self.entry.version.as_bytes();
        let sha = self.entry.sha256_hex.as_bytes();
        let mut out = Vec::with_capacity(2 + 1 + id.len() + 1 + ver.len() + 64 + 8);
        out.push(self.mod_index);
        out.push(self.total_mods);
        out.push(id.len() as u8);
        out.extend_from_slice(id);
        out.push(ver.len() as u8);
        out.extend_from_slice(ver);
        out.extend_from_slice(sha);
        out.extend_from_slice(&self.entry.byte_len.to_le_bytes());
        out.extend_from_slice(&self.entry.permissions_mask.to_le_bytes());
        (out.len() <= 255).then_some(out)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 3 {
            return None;
        }
        let mod_index = bytes[0];
        let total_mods = bytes[1];
        let mut pos = 2usize;

        let id_len = usize::from(*bytes.get(pos)?);
        pos += 1;
        let id = std::str::from_utf8(bytes.get(pos..pos + id_len)?)
            .ok()?
            .to_string();
        if !crate::manifest::is_valid_id(&id) {
            return None;
        }
        pos += id_len;

        let ver_len = usize::from(*bytes.get(pos)?);
        pos += 1;
        let version = std::str::from_utf8(bytes.get(pos..pos + ver_len)?)
            .ok()?
            .to_string();
        if !is_valid_manifest_version(&version) {
            return None;
        }
        pos += ver_len;

        let sha256_hex = std::str::from_utf8(bytes.get(pos..pos + 64)?)
            .ok()?
            .to_string();
        if !is_valid_sha256_hex(&sha256_hex) {
            return None;
        }
        pos += 64;

        let byte_len = u32::from_le_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?);
        pos += 4;
        let permissions_mask = u32::from_le_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?);
        pos += 4;
        if pos != bytes.len() {
            return None;
        }

        Some(Self {
            mod_index,
            total_mods,
            entry: ClientModEntry {
                id,
                version,
                sha256_hex,
                byte_len,
                permissions_mask,
            },
        })
    }
}

/// Decoded `CsModChunk` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModChunkPacket {
    pub mod_index: u8,
    pub offset: u32,
    pub data: Vec<u8>,
}

impl ModChunkPacket {
    pub fn encode(&self) -> Option<Vec<u8>> {
        if self.data.len() > MOD_CHUNK_MAX_DATA {
            return None;
        }
        let mut out = Vec::with_capacity(5 + self.data.len());
        out.push(self.mod_index);
        out.extend_from_slice(&self.offset.to_le_bytes());
        out.extend_from_slice(&self.data);
        Some(out)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 5 {
            return None;
        }
        let mod_index = bytes[0];
        let offset = u32::from_le_bytes(bytes[1..5].try_into().ok()?);
        let data = bytes[5..].to_vec();
        Some(Self {
            mod_index,
            offset,
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hook_is_known_by_its_number_and_its_name() {
        for hook in HookId::ALL.iter().copied() {
            assert_eq!(HookId::from_u32(hook as u32), Some(hook));
            assert_eq!(HookId::from_name(hook.as_name()), Some(hook));
            assert!((hook as u32) < 128, "the mask of the host ends there");
        }
        assert_eq!(HookId::from_name("PlayerSpawn"), Some(HookId::PlayerSpawn));
        assert_eq!(
            HookId::from_name("take_damage"),
            Some(HookId::PlayerTakeDamage)
        );
        assert_eq!(HookId::from_name("eng"), None);
    }

    #[test]
    fn hook_action_and_wire_codecs_roundtrip() {
        assert_eq!(HookAction::from_i32(0), HookAction::Continue);
        assert_eq!(HookAction::from_i32(2), HookAction::Override);
        assert_eq!(HookAction::from_i32(3), HookAction::Supercede);
        assert_eq!(HookId::from_name("start_frame"), Some(HookId::StartFrame));
        assert_eq!(
            HookId::from_name("eng_emit_sound"),
            Some(HookId::EngEmitSound)
        );
        assert_eq!(
            HookId::from_name("player_take_damage"),
            Some(HookId::PlayerTakeDamage)
        );
        assert_eq!(
            HookId::from_name("players_should_collide"),
            Some(HookId::PlayersShouldCollide)
        );
        assert_eq!(
            HookId::from_u32(HookId::BombDefused as u32),
            Some(HookId::BombDefused)
        );
        assert_eq!(HookId::HostageRescued.as_name(), "hostage_rescued");

        let manifest = ModManifestPacket {
            mod_index: 0,
            total_mods: 2,
            entry: ClientModEntry {
                id: "custom_hud".to_string(),
                version: "1.0.0".to_string(),
                sha256_hex: "a".repeat(64),
                byte_len: 4096,
                permissions_mask: 0b101,
            },
        };
        let enc_m = manifest.encode().expect("fits usermsg limit");
        assert!(enc_m.len() <= 255);
        let mut longest = manifest.clone();
        longest.entry.id = "a".repeat(48);
        longest.entry.version = "1".repeat(24);
        assert!(longest.encode().unwrap().len() <= 192);
        assert_eq!(ModManifestPacket::decode(&enc_m), Some(manifest));

        let chunk = ModChunkPacket {
            mod_index: 1,
            offset: 180,
            data: vec![0xCA, 0xFE, 0xBA, 0xBE],
        };
        let enc_c = chunk.encode().expect("chunk fits");
        assert_eq!(ModChunkPacket::decode(&enc_c), Some(chunk));
    }

    #[test]
    fn gap_301_manifest_packet_validates_id_version_sha256() {
        let build_raw = |id: &str, version: &str, sha: &[u8]| -> Vec<u8> {
            let mut out = Vec::new();
            out.push(0u8);
            out.push(1u8);
            out.push(id.len() as u8);
            out.extend_from_slice(id.as_bytes());
            out.push(version.len() as u8);
            out.extend_from_slice(version.as_bytes());
            out.extend_from_slice(sha);
            out.extend_from_slice(&128u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out
        };

        let valid_sha = "0123456789abcdef".repeat(4);

        // Multi-byte UTF-8 64-byte sha256 that would panic byte-slicing `&sha[..16]`.
        let multibyte_sha = "é".repeat(32);
        assert_eq!(multibyte_sha.len(), 64);
        assert!(
            ModManifestPacket::decode(&build_raw("hud_mod", "1.0.0", multibyte_sha.as_bytes()))
                .is_none()
        );
        assert!(
            ModManifestPacket {
                mod_index: 0,
                total_mods: 1,
                entry: ClientModEntry {
                    id: "hud_mod".into(),
                    version: "1.0.0".into(),
                    sha256_hex: multibyte_sha,
                    byte_len: 128,
                    permissions_mask: 0,
                },
            }
            .encode()
            .is_none()
        );

        // Non-hex ASCII sha256 rejected in both encode and decode.
        let non_hex_sha = "g".repeat(64);
        assert!(
            ModManifestPacket::decode(&build_raw("hud_mod", "1.0.0", non_hex_sha.as_bytes()))
                .is_none()
        );
        assert!(
            ModManifestPacket {
                mod_index: 0,
                total_mods: 1,
                entry: ClientModEntry {
                    id: "hud_mod".into(),
                    version: "1.0.0".into(),
                    sha256_hex: non_hex_sha,
                    byte_len: 128,
                    permissions_mask: 0,
                },
            }
            .encode()
            .is_none()
        );

        // TOML injection / metacharacters in version or id rejected in encode and decode.
        for bad_ver in [
            "1.0\"\npermissions=[\"input\"]",
            "1.0[mod]",
            "1.0=2",
            "1.0\r\n",
            "",
        ] {
            assert!(
                ModManifestPacket::decode(&build_raw("hud_mod", bad_ver, valid_sha.as_bytes()))
                    .is_none(),
                "decode should reject bad version `{bad_ver}`"
            );
            assert!(
                ModManifestPacket {
                    mod_index: 0,
                    total_mods: 1,
                    entry: ClientModEntry {
                        id: "hud_mod".into(),
                        version: bad_ver.into(),
                        sha256_hex: valid_sha.clone(),
                        byte_len: 128,
                        permissions_mask: 0,
                    },
                }
                .encode()
                .is_none(),
                "encode should reject bad version `{bad_ver}`"
            );
        }

        for bad_id in ["bad\"id", "../escape", "UPPER", ""] {
            assert!(
                ModManifestPacket::decode(&build_raw(bad_id, "1.0.0", valid_sha.as_bytes()))
                    .is_none(),
                "decode should reject bad id `{bad_id}`"
            );
            assert!(
                ModManifestPacket {
                    mod_index: 0,
                    total_mods: 1,
                    entry: ClientModEntry {
                        id: bad_id.into(),
                        version: "1.0.0".into(),
                        sha256_hex: valid_sha.clone(),
                        byte_len: 128,
                        permissions_mask: 0,
                    },
                }
                .encode()
                .is_none(),
                "encode should reject bad id `{bad_id}`"
            );
        }

        // Trailing garbage bytes rejected.
        let mut with_trailing = build_raw("my_hud-2", "1.0.0-rc.1+build42", valid_sha.as_bytes());
        with_trailing.push(0xFF);
        assert!(ModManifestPacket::decode(&with_trailing).is_none());

        // Valid packet succeeds in encode & decode.
        let valid = ModManifestPacket {
            mod_index: 0,
            total_mods: 1,
            entry: ClientModEntry {
                id: "my_hud-2".into(),
                version: "1.0.0-rc.1+build42".into(),
                sha256_hex: "0123456789ABCDEFabcdef01234567890123456789ABCDEFabcdef0123456789"
                    .into(),
                byte_len: 512,
                permissions_mask: 0,
            },
        };
        let encoded = valid.encode().expect("valid manifest encodes");
        assert_eq!(ModManifestPacket::decode(&encoded), Some(valid));
    }
}
