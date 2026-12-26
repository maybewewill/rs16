//! The HUD state the user messages build up, and [`ClientEffects`], which ties the effect
//! modules (events, temp entities, sound, HUD) together behind one `handle` the connection calls
//! for every parsed svc message.
//!
//! Registration and framing follow Xash3D FWGS (GPL-3.0-or-later, read 2026-11-23):
//! `CL_RegisterUserMessage` (`engine/client/cl_parse.c`: a number, a size, a 16 byte name; the
//! table is by name) and `CL_ParseUserMessage` (`svc_*` ids above the engine's own are looked up
//! and handed to the game by name). The decoding of each message is `cs_proto48::usermsg`'s
//! (`CsUserMsg`); this module is the reducer over it. The game's HUD code (cs16-client
//! `cl_dll/hud*.cpp`, Valve-licensed) is not ported: what each message means comes from what the
//! server writes (`ReGameDLL_CS`) and from `cs-game`'s own HUD tests, and where a meaning could
//! not be settled it is marked "assumption".
//!
//! A message the registry has a name for but this reducer does not model, and a message with a
//! name this client has never heard of, is kept in [`HudState::unknown_messages`]: a mod's HUD
//! reads its own messages from there.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use cs_proto48::bitbuf::raw_byte;
use cs_proto48::messages::{CustomizationMsg, SpawnStaticMsg, SvcMessage};
use cs_proto48::tempent::TempEffect;
use cs_proto48::usermsg::CsUserMsg;
use glam::Vec3;

use crate::events::{EventFx, EventQueue, FiredEvent, FxEnv, ViewAnim, WeaponFireFx};
use crate::gunsmoke::smoke_of_shot;
use crate::screen_text::{ScreenText, ScreenTexts};
use crate::sound::{
    PITCH_NORM, SoundCommand, SoundQueue, SoundStart, VoiceEvent, VoiceQueue, chan,
};
use crate::tempents::{
    Corpse, FizzSource, FxRandom, FxTrace, FxWorld, ModelRef, RenderEffect, SmokeCloudConfig,
    TempEntClock, TempEnts,
};

/// `FFADE_*` flags (`screenfade.h`).
pub const FFADE_IN: u16 = 0x0000;
pub const FFADE_OUT: u16 = 0x0001;
pub const FFADE_MODULATE: u16 = 0x0002;
pub const FFADE_STAYOUT: u16 = 0x0004;
/// 8.8 instead of 4.12 fixed point for `duration` / `hold_time` (hw.dll `0x10232160`).
pub const FFADE_LONGFADE: u16 = 0x0008;

/// The entries each log of the HUD keeps (oldest dropped).
pub const LOG_CAPACITY: usize = 64;
/// Messages of unknown name kept for mods.
pub const UNKNOWN_CAPACITY: usize = 256;
/// Bytes of MOTD kept, a longer one is cut (client.dll 0x100acb30).
pub const MAX_MOTD_BYTES: usize = 1535;
/// Bytes of a multipart menu kept.
pub const MAX_MENU_BYTES: usize = 8 * 1024;
/// Teams with a score.
pub const MAX_TEAM_SCORES: usize = 16;
/// Changes of the radar dot of a player who used the radio (client.dll `0x10064bc0`).
const RADIO_BLINKS: u32 = 22;
/// Changes of the radar dot of a killed hostage (client.dll `0x10053480`).
const KILLED_HOSTAGE_BLINKS: u32 = 15;
/// "Until something stops it": a voice, the bomb, a hostage.
const ENDLESS_BLINKS: u32 = 99_999;
/// Hostages the client has room for (client.dll `0x100534d0`).
const MAX_HOSTAGE_ID: u8 = 24;

/// Blinking of a radar dot (client.dll `0x1004e6c0`). Drawing the dot moves it on, so it stands
/// still while the radar is hidden.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Blink(Cell<BlinkState>);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct BlinkState {
    /// When it changes next; `None` while nothing blinks. The original keeps it as a `float`.
    next: Option<f32>,
    lit: bool,
    left: u32,
}

impl Blink {
    /// The next change comes at once and `changes` more follow; the dot stays as it is.
    fn hurry(&mut self, changes: u32) {
        let s = self.0.get_mut();
        s.next = Some(f32::NEG_INFINITY);
        s.left = changes;
    }

    /// The first drawing turns the dot off, `period` later it is lit for the first time.
    pub fn start(&mut self, changes: u32) {
        self.0.set(BlinkState {
            next: Some(f32::NEG_INFINITY),
            lit: true,
            left: changes,
        });
    }

    /// Whether the dot is lit in the picture drawn at `now`, with a change every `period` seconds.
    pub fn step(&self, now: f64, period: f64) -> bool {
        let mut s = self.0.get();
        let now = now as f32;
        if s.left > 0 && s.next.is_some_and(|next| now > next) {
            s.next = Some((f64::from(now) + period) as f32);
            s.lit = !s.lit;
            s.left -= 1;
            self.0.set(s);
        }
        s.lit && s.left > 0
    }

    pub fn is_running(&self) -> bool {
        self.0.get().next.is_some()
    }
}

/// A hostage on the radar (`HostagePos`, `HostageK`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HostageDot {
    pub origin: Vec3,
    pub killed: bool,
    pub blink: Blink,
}

/// One weapon of the HUD's weapon table (`WeaponList`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeaponInfo {
    pub name: String,
    pub ammo1_type: u8,
    pub ammo1_max: u8,
    pub ammo2_type: u8,
    pub ammo2_max: u8,
    pub slot: u8,
    pub position: u8,
    pub weapon_id: u8,
    pub flags: u8,
}

/// What the HUD keeps of the client data between two calls of `HUD_UpdateClientData` (client.dll
/// `0x10047760`): the engine makes the call before it reads the packets of a frame, and in a demo
/// for every recorded client data. The spectator bars and the parts of the HUD that need the suit
/// wait for it; everything else follows the messages at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HudClientData {
    /// `gHUD.m_iWeaponBits & (1 << WEAPON_SUIT)`.
    pub suit: bool,
    /// `g_iUser1` at the call: the spectator bars are up while it is not 0 (`0x100ab0a0`).
    pub observer_mode: i32,
}

impl HudClientData {
    pub fn new(weapon_bits: u32, observer_mode: i32) -> Self {
        Self {
            suit: weapon_bits >> 31 != 0,
            observer_mode,
        }
    }
}

/// The active `CurWeapon` the server sent last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrentWeapon {
    pub is_active: bool,
    pub weapon_id: u8,
    pub clip: i8,
}

/// A row of the scoreboard (`ScoreInfo`, `ScoreAttrib`, `TeamInfo`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerScore {
    pub frags: i16,
    pub deaths: i16,
    pub class_id: i16,
    pub team_id: i16,
    /// `ScoreAttrib`: bit 0 dead (`SCORE_STATUS_DEAD`), bit 1 carries the bomb
    /// (`SCORE_STATUS_BOMB`), bit 2 is the VIP (`SCORE_STATUS_VIP`), ReGameDLL_CS
    /// `regamedll/dlls/cdll_dll.h:63-67`.
    pub attrib: u8,
    /// `TeamInfo`: `TERRORIST`, `CT`, `SPECTATOR`, `UNASSIGNED`.
    pub team: String,
    /// `svc_pings` round trip in milliseconds (the engine's `cl.players[slot].ping`, shown in
    /// the scoreboard Latency column; 0 = not measured yet).
    pub ping: u16,
    /// `svc_pings` packet loss in percent.
    pub loss: u8,
}

/// A status icon (`StatusIcon`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusIcon {
    /// 0 hides it, 1 shows it, 2 makes it flash.
    pub status: u8,
    pub color: Option<[u8; 3]>,
}

/// The four places of the status icons, the first one lowest (client.dll 0x100657f0): an icon keeps
/// its place, a new one takes the first free place, or the first of all when none is free.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusIcons([Option<(String, StatusIcon)>; 4], bool);

impl StatusIcons {
    fn place(&self, name: &str) -> Option<usize> {
        self.0.iter().position(|s| {
            s.as_ref()
                .is_some_and(|(n, _)| n.eq_ignore_ascii_case(name))
        })
    }

    pub fn set(&mut self, name: &str, icon: StatusIcon) {
        let free = || self.0.iter().position(Option::is_none);
        let place = self.place(name).or_else(free).unwrap_or(0);
        self.0[place] = Some((name.to_string(), icon));
        self.1 = true;
    }

    /// The element is drawn, and counts its flashing, from the first icon after a `ResetHUD`, even
    /// when no icon is left (client.dll `0x100657f0`, `0x100659b0`).
    pub fn started(&self) -> bool {
        self.1
    }

    pub fn remove(&mut self, name: &str) {
        if let Some(place) = self.place(name) {
            self.0[place] = None;
        }
    }

    pub fn get(&self, name: &str) -> Option<&StatusIcon> {
        self.0[self.place(name)?].as_ref().map(|(_, icon)| icon)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &StatusIcon)> {
        self.0.iter().flatten().map(|(name, icon)| (&**name, icon))
    }
}

impl PlayerScore {
    /// The number that colours the player's name (client.dll `0x1002ea10`): `TeamInfo` sets it from
    /// the name of the team, `ScoreInfo` does not.
    pub fn team_number(&self) -> u8 {
        match self.team.as_str() {
            "TERRORIST" => 1,
            "CT" => 2,
            _ => 0,
        }
    }
}

/// A kill (`DeathMsg`, client.dll `0x10048270`). The names and their colours are those of the
/// moment it came.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeathNotice {
    pub killer: u8,
    pub victim: u8,
    pub headshot: bool,
    pub weapon: String,
    /// [`PlayerScore::team_number`] of the two.
    pub killer_team: u8,
    pub victim_team: u8,
    /// The names, which the shell knows.
    pub killer_name: Option<String>,
    pub victim_name: Option<String>,
}

impl DeathNotice {
    /// Keeps the names the players have now; `names` counts from slot 0.
    pub fn named(mut self, names: &BTreeMap<u8, String>) -> Self {
        let of = |slot: u8| names.get(&slot.checked_sub(1)?).cloned();
        self.killer_name = of(self.killer);
        self.victim_name = of(self.victim);
        self
    }

    /// What the console gets of it (client.dll `0x10048270`): the line end is a print of its own.
    pub fn console_prints(&self) -> [String; 2] {
        let text = self.console_text();
        [text.trim_end_matches('\n').to_string(), "\n".to_string()]
    }

    fn console_text(&self) -> String {
        let killer = self.killer_name.as_deref().unwrap_or_default();
        let victim = self.victim_name.as_deref().unwrap_or_default();
        let weapon = self.weapon.as_str();
        if self.victim == u8::MAX {
            return format!("{killer} killed a {weapon}\n");
        }
        let stars = if self.headshot { " ***" } else { "" };
        let mut text = if self.killer == self.victim || self.killer == 0 {
            let how = if weapon == "world" {
                "died"
            } else {
                "killed self"
            };
            format!("{victim} {how}")
        } else if weapon == "teammate" {
            format!("{killer} killed his teammate {victim}")
        } else {
            let before = if self.headshot { "*** " } else { "" };
            format!("{before}{killer} killed {victim}")
        };
        if weapon != "world" && weapon != "teammate" {
            let with = if self.headshot {
                "with a headshot from"
            } else {
                "with"
            };
            text += &format!(" {with} {weapon}");
        }
        text + stars + "\n"
    }
}

/// A chat line (`SayText`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatLine {
    pub sender: u8,
    pub text: String,
    pub params: Vec<String>,
}

/// A text message (`TextMsg`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextLine {
    /// `HUD_PRINTNOTIFY` 1, `HUD_PRINTCONSOLE` 2, `HUD_PRINTTALK` 3, `HUD_PRINTCENTER` 4,
    /// `HUD_PRINTRADIO` 5.
    pub dest: u8,
    pub message: String,
    pub params: Vec<String>,
}

/// Numbers of windows in `VGUIMenu`.
const VGUI_MENU_MOTD: u8 = 5;
const VGUI_MENU_SPEC_HELP: u8 = 9;
const VGUI_MENU_BUY: u8 = 28;

/// A menu the server asks for (`ShowMenu`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuState {
    pub keys: u16,
    /// Seconds it stays; -1 for ever.
    pub display_time: i8,
    pub multipart: bool,
    pub text: String,
}

/// A VGUI menu the server asks for (`VGUIMenu`): the buy menu, the team menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VguiMenuState {
    pub menu_id: u8,
    pub keys: u16,
    pub time: i8,
    pub multipart: bool,
    pub name: String,
}

impl VguiMenuState {
    /// A window the client opens by its number, like the message of the day.
    pub fn window(menu_id: u8) -> Self {
        Self {
            menu_id,
            keys: 0x3ff,
            time: -1,
            multipart: false,
            name: String::new(),
        }
    }
}

/// The progress bar of defusing and planting (`BarTime`, `BarTime2`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarState {
    /// Seconds the bar takes; 0 clears it.
    pub duration: u16,
    pub start_percent: u16,
    /// Client time it started.
    pub started_at: f64,
}

/// The damage taken last (`Damage`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageState {
    pub armor: u8,
    pub health: u8,
    pub bits: u32,
    pub origin: Vec3,
}

/// Where a titled message came from; it decides the font and the look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudTextSource {
    /// The `HudText` message (`Legacy_CreditsFont`).
    HudText,
    /// The `HudTextArgs` and `HudTextPro` messages (`CreditsFont`).
    HudTextArgs,
    /// The client's own hint; its text is a token, not the name of a title.
    ClientHint,
}

/// Localized tutor/hint entry from `HudText`, `HudTextPro`, or `HudTextArgs`.
#[derive(Debug, Clone, PartialEq)]
pub struct HudTextEntry {
    pub text: String,
    pub args: Vec<String>,
    pub style: u8,
    pub source: HudTextSource,
    pub received_at: f64,
}

/// A screen fade (`ScreenFade`): the engine's own message, kept for the shell to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenFade {
    pub duration: u16,
    pub hold_time: u16,
    pub flags: u16,
    pub color: [u8; 4],
    pub started_at: f64,
}

/// The engine's screen shake (`ScreenShake` message, hw.dll `0x102322c0`; per-frame update
/// `0x10231250`; `pfnApplyShake` `0x102311e0`).
///
/// The message carries `amplitude` and `duration` in 4.12 fixed point (`/ 4096`) and `frequency`
/// in 8.8 (`/ 256`). A new message restarts the clock (`end = now + duration`) but only ever
/// raises the amplitude; the shake ends when the clock, the (decaying) amplitude, the duration
/// or the frequency run out. Every `duration / frequency` seconds a new random offset
/// (`RandomFloat(-amplitude, amplitude)` per axis, a quarter of that for the roll) is drawn and
/// scaled by `sin(frequency^2 / fraction * now) * fraction^2`, `fraction = (now - end) /
/// duration`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScreenShake {
    pub amplitude: f32,
    pub duration: f32,
    pub frequency: f32,
    /// Absolute time the shake ends; `0.0` while idle.
    pub end: f64,
    next_shake: f64,
    offset: [f32; 3],
    angle: f32,
    /// The offset `pfnApplyShake` adds to the view origin (`vieworg += factor * offset`).
    pub applied_offset: [f32; 3],
    /// The roll `pfnApplyShake` adds to the view angles (`viewangles[ROLL] += factor * roll`).
    pub applied_roll: f32,
}

impl ScreenShake {
    /// The `ScreenShake` user message (`sub_102322C0`).
    pub fn message(&mut self, amplitude: u16, duration: u16, frequency: u16, now: f64) {
        self.duration = f32::from(duration) / 4096.0;
        self.end = f64::from(self.duration) + now;
        let amp = f32::from(amplitude) / 4096.0;
        if amp > self.amplitude {
            self.amplitude = amp;
        }
        self.next_shake = 0.0;
        self.frequency = f32::from(frequency) / 256.0;
    }

    /// Whether a shake is running.
    pub fn is_active(&self) -> bool {
        self.end != 0.0
    }

    /// The per-frame update (`sub_10231250`): `now` is the client time, `frametime` the time
    /// since the previous frame.
    pub fn update(&mut self, now: f64, frametime: f64, rng: &mut crate::tempents::FxRandom) {
        if now > self.end || self.duration <= 0.0 || self.amplitude <= 0.0 || self.frequency <= 0.0
        {
            if self.end != 0.0 {
                self.end = 0.0;
                self.applied_offset = [0.0; 3];
                self.applied_roll = 0.0;
            }
            return;
        }
        if now > self.next_shake {
            self.next_shake = f64::from(self.duration / self.frequency) + now;
            for o in &mut self.offset {
                *o = rng.float(-self.amplitude, self.amplitude);
            }
            self.angle = rng.float(-self.amplitude * 0.25, self.amplitude * 0.25);
        }
        let fraction = ((now - self.end) / f64::from(self.duration)) as f32;
        let phase = if fraction != 0.0 {
            (self.frequency / fraction) * self.frequency
        } else {
            0.0
        };
        let scale = (f64::from(phase) * now).sin() as f32 * (fraction * fraction);
        self.applied_offset = self.offset.map(|o| o * scale);
        self.applied_roll = self.angle * scale;
        self.amplitude -= (frametime as f32 / (self.frequency * self.duration)) * self.amplitude;
    }
}

/// The objective icon (`Scenario`).
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioIcon {
    pub sprite: String,
    pub alpha: u8,
    pub flash: Option<(i16, i16)>,
}

/// A user message the reducer keeps raw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownUserMsg {
    pub id: u8,
    pub name: String,
    pub payload: Vec<u8>,
}

/// A registered user message (`svc_newusermsg`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserMessageInfo {
    pub name: String,
    /// The fixed size, or -1 for a variable one.
    pub size: i8,
}

/// Distance fog parameters (`Fog` usermsg / `env_fog`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogState {
    pub color: [u8; 3],
    pub density: f32,
}

/// Player custom spray metadata (`svc_customization`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomDecalInfo {
    pub player: u8,
    pub filename: String,
    pub flags: u8,
    pub md5: Option<[u8; 16]>,
}

/// Authentic GoldSrc default lightstyle pattern for style index `idx` (0..64).
pub fn default_lightstyle(idx: usize) -> String {
    match idx {
        0 => "m",
        1 => "mmnmmommommnonmmonqnmmo",
        2 => "abcdefghijklmnopqrstuvwxyzyxwvutsrqponmlkjihgfedcba",
        3 => "mmmmmaaaaammmmmaaaaaabcdefgabcdefg",
        4 => "mamamamamama",
        5 => "jklmnopqrstuvwxyzyxwvutsrqponmlkj",
        6 => "nmonqnmomnmomomno",
        7 => "mmmaaaabcdefgmmmmaaaammmaamm",
        8 => "mmmaaammmaaammmabcdefaaaammmmabcdefmmmaaaa",
        9 => "aaaaaaaazzzzzzzz",
        10 => "mmamammmmammamamaaamammma",
        11 => "abcdefghijklmnopqrrqponmlkjihgfedcba",
        _ => "m",
    }
    .to_string()
}

pub fn default_lightstyles() -> [String; 64] {
    std::array::from_fn(default_lightstyle)
}

/// What the lights of the style of a letter below `a` are multiplied with: its negative number,
/// taken for one without a sign, makes everything they touch as bright as can be.
const UNSIGNED_LIGHT: f32 = 1.0e4;

/// Evaluate GoldSrc 10 Hz lightstyles (`R_AnimateLight`, `hw.dll` `0x10241900`): `'a' -> 0.0`,
/// `'m' -> 1.0` (264 there), `'z' -> 25/12`, an empty style 256.
pub fn evaluate_lightstyles(styles: &[String; 64], time: f32) -> [f32; 64] {
    let mut out = [1.0f32; 64];
    let frame = (time.max(0.0) * 10.0).floor() as usize;
    for (slot, pat) in styles.iter().enumerate() {
        let bytes = pat.as_bytes();
        if bytes.is_empty() {
            out[slot] = 256.0 / 264.0;
            continue;
        }
        let b = bytes[frame % bytes.len()];
        out[slot] = match b.checked_sub(b'a') {
            Some(steps) => (f32::from(steps) / 12.0).min(2.5),
            None => UNSIGNED_LIGHT,
        };
    }
    out
}

/// What the pickup history on the right of the screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickupKind {
    Weapon { weapon_id: u8 },
    Ammo { ammo_id: u8, amount: u8 },
    Item { classname: String },
}

/// The line about the player or hostage in the crosshair (`CHudStatusBar`, client.dll
/// `0x10065c00`): what `StatusText` and `StatusValue` sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusBar {
    format: String,
    /// Number 0 stands for the parts without a number.
    values: [i16; 8],
    changed: bool,
    /// A text came since the last `ResetHUD`: without one the line is not drawn (`0x10066050`).
    active: bool,
}

/// A piece of the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusPart {
    Text(String),
    /// `%c`: 1 a friend, 2 an enemy, 3 a hostage.
    Relation(i16),
    /// `%h`: the word "Health".
    Health,
    /// `%i`
    Number(i16),
    /// `%p`: the name of this player, in the colour of the team for the whole line.
    Player(u8),
}

impl Default for StatusBar {
    fn default() -> Self {
        Self {
            format: String::new(),
            values: [1, 0, 0, 0, 0, 0, 0, 0],
            changed: true,
            active: false,
        }
    }
}

impl StatusBar {
    /// `StatusText`: only line 0 exists.
    pub fn set_text(&mut self, line: u8, text: &str) {
        if line == 0 {
            self.format = text.to_owned();
            self.changed = true;
            self.active = true;
        }
    }

    /// `StatusValue`
    pub fn set_value(&mut self, index: u8, value: i16) {
        if (1..8).contains(&index) {
            self.values[usize::from(index)] = value;
            self.changed = true;
        }
    }

    /// The next picture makes the line anew.
    fn will_be_read(&self) -> bool {
        self.active && self.changed
    }

    pub fn format(&self) -> &str {
        &self.format
    }

    /// The pieces of `format`, all for one line of the screen. A line of the format begins with
    /// the number of a value and is left out while that is 0.
    pub fn parts(&self, format: &str) -> Vec<StatusPart> {
        /// `atoi` of the digits at the front, and what follows them.
        fn number(text: &str) -> (usize, &str) {
            let end = text
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(text.len());
            (text[..end].parse().unwrap_or(0), &text[end..])
        }
        let mut parts = Vec::new();
        let mut plain = String::new();
        for line in format.split('\n') {
            let (index, mut rest) = number(line);
            if self.values.get(index).is_none_or(|&v| v == 0) {
                continue;
            }
            while let Some(c) = rest.chars().next() {
                rest = &rest[c.len_utf8()..];
                if c != '%' {
                    plain.push(c);
                    continue;
                }
                let Some(kind) = rest.chars().next() else {
                    break;
                };
                rest = &rest[kind.len_utf8()..];
                if kind == '%' {
                    plain.push('%');
                    continue;
                }
                let (index, after) = number(rest);
                rest = after;
                let Some(&value) = self.values.get(index) else {
                    continue;
                };
                let part = match kind {
                    'c' => StatusPart::Relation(value),
                    'h' => StatusPart::Health,
                    'i' => StatusPart::Number(value),
                    'p' => StatusPart::Player(u8::try_from(value).unwrap_or(0)),
                    _ => continue,
                };
                if !plain.is_empty() {
                    parts.push(StatusPart::Text(std::mem::take(&mut plain)));
                }
                parts.push(part);
            }
        }
        if !plain.is_empty() {
            parts.push(StatusPart::Text(plain));
        }
        parts
    }
}

pub const HIDEHUD_WEAPONS: u8 = 1 << 0;
pub const HIDEHUD_FLASHLIGHT: u8 = 1 << 1;
pub const HIDEHUD_ALL: u8 = 1 << 2;
pub const HIDEHUD_HEALTH: u8 = 1 << 3;
pub const HIDEHUD_TIMER: u8 = 1 << 4;
pub const HIDEHUD_MONEY: u8 = 1 << 5;
pub const HIDEHUD_CROSSHAIR: u8 = 1 << 6;

/// Everything the HUD shows, as the server's messages left it.
#[derive(Debug, Clone)]
pub struct HudState {
    /// The messages the server registered, by number.
    pub user_messages: BTreeMap<u8, UserMessageInfo>,
    pub health: u8,
    /// `Health` came: before that nothing of the health display is drawn, the radar included
    /// (client.dll `0x1004ff60` switches the element on).
    pub health_told: bool,
    /// `Battery`: the armor points.
    pub armor: i16,
    /// `Battery` came: before that no armor is drawn (`0x100472e0`).
    pub armor_told: bool,
    /// `ArmorType`: `0` vest only, `1` vest and helmet (verified via Ghidra retail `client.dll`
    /// `FUN_10046f20`; matches `cs-game` `send_armor_type` and HUD sprite selection).
    pub armor_type: u8,
    pub money: i32,
    /// What the last `Money` changed.
    pub money_change: i32,
    /// Counts the `Money`s that changed something.
    pub money_change_seq: u32,
    /// The last `Money` changed something and asked for the change to be shown.
    pub money_flash: bool,
    /// `BlinkAcct`: how many times the account blinks.
    pub blink_account: u8,
    /// Monotonic counter incremented each time a `BlinkAcct` message arrives.
    pub blink_account_seq: u32,
    pub current_weapon: Option<CurrentWeapon>,
    /// Counts the active `CurWeapon`s: each one makes the ammo bright again.
    pub current_weapon_seq: u32,
    /// The last clip count each weapon was reported with.
    pub clips: BTreeMap<u8, i8>,
    /// `AmmoX`: the ammunition by ammo type.
    pub ammo: BTreeMap<u8, u8>,
    /// `WeaponList`: the table of weapons by id.
    pub weapons: BTreeMap<u8, WeaponInfo>,
    /// `WeapPickup`, `AmmoPickup` and `ItemPickup` in the order they came, for the pickup history.
    pub pickups: VecDeque<PickupKind>,
    /// `SetFOV`; in a demo what the recording client had. 0 is `default_fov`.
    pub fov: u8,
    /// `HideWeapon`: the `HIDEHUD_*` bits.
    pub hidden: u8,
    /// The crosshair of the free look (`Crosshair`): not 0 is on.
    pub crosshair: u8,
    pub item_status: u8,
    /// `RoundTime`: the seconds left when it arrived.
    pub round_time: u16,
    /// Client time `RoundTime` arrived.
    pub round_time_at: f64,
    /// The drawn clock (`gHUD.m_flTime`) and the time on it at which the round ends; the end is
    /// set by the first picture after `RoundTime` (client.dll `0x1004dd80`).
    pub round_clock: Option<(f32, f32)>,
    /// The same one picture earlier: the bar of a spectator is written before the HUD is drawn.
    pub round_clock_before: Option<(f32, f32)>,
    /// `RoundTime` came after the last picture.
    pub round_time_new: bool,
    /// The round timer is drawn: from the start (`client.dll:0x10050ae9`) until the bomb is
    /// planted (`0x10052fa9`), and again after `ShowTimer` (`0x10053826`).
    pub timer_visible: bool,
    pub status_icons: StatusIcons,
    pub status_bar: StatusBar,
    /// The player a status bar or a spectator looked at last (client.dll `0x10117db4`), 0 at first.
    pub last_player: u8,
    pub players: BTreeMap<u8, PlayerScore>,
    /// `TeamScore`.
    pub team_scores: BTreeMap<String, i16>,
    pub deaths: VecDeque<DeathNotice>,
    /// When each player last died (`DeathMsg`).
    pub died: BTreeMap<u8, f64>,
    pub chat: VecDeque<ChatLine>,
    pub text: VecDeque<TextLine>,
    /// `svc_centerprint` or a `TextMsg` for the centre; a carriage return ends a line.
    pub center_print: Option<String>,
    pub audio: VecDeque<(u8, String, i16)>,
    /// The blinking radar dots of players who use the radio or talk, by 1-based number.
    pub player_blinks: BTreeMap<u8, Blink>,
    /// The players whose voice sounds, by 1-based number.
    pub talking: BTreeSet<u8>,
    pub reload_sounds: VecDeque<(u8, u8)>,
    /// `Radar`: where each teammate is.
    pub radar: BTreeMap<u8, Vec3>,
    pub hostages: BTreeMap<u8, HostageDot>,
    pub hostages_killed: VecDeque<u8>,
    /// The bomb on the ground (`BombDrop`) or planted; `None` once picked up.
    pub bomb: Option<(Vec3, bool)>,
    pub bomb_blink: Blink,
    pub bar: Option<BarState>,
    pub menu: Option<MenuState>,
    /// The window that is open: a menu, the message of the day or a text.
    pub vgui_menu: Option<VguiMenuState>,
    /// The windows that open one after the other when that one closes.
    pub vgui_waiting: VecDeque<VguiMenuState>,
    pub buy_closed: bool,
    /// `MOTD`, the parts received so far; complete when [`HudState::motd_complete`].
    pub motd: String,
    pub motd_complete: bool,
    /// The title of the window with the message: [`HudState::server_name`] when it opened. A plugin
    /// names its page by a `ServerName` before and the real one after it.
    pub motd_title: String,
    /// The player closed the help for spectators; the client takes this back.
    pub spec_help_closed: bool,
    pub server_name: String,
    pub damage: Option<DamageState>,
    pub damage_history: VecDeque<(DamageState, f64)>,
    /// Monotonic counter incremented on every `Damage` user message.
    pub damage_seq: u32,
    pub hud_texts: VecDeque<HudTextEntry>,
    pub allow_spec: bool,
    pub spec_health: Option<(u8, u8)>,
    /// Counts `SpecHealth`, `SpecHealth2`, `ResetHUD` and, while there is a status bar, `StatusText`
    /// and `StatusValue`: they make client.dll fill the spectator bars anew (0x10051d60,
    /// 0x10051d10, 0x10057ca0, 0x10065c00).
    pub spectator_updates: u32,
    /// `HealthInfo` (build 10210): per-player health keyed by 1-based `player_id`.
    pub player_health: BTreeMap<u8, i32>,
    /// The health the spectator bars show beside a name (client.dll `0x1012581c`), from the line
    /// about whoever is in the crosshair and from `HLTV`. The scores do not show it.
    pub seen_health: BTreeMap<u8, i32>,
    /// The fields of view of the players for a watcher of HLTV, 0 for the default.
    pub player_fov: BTreeMap<u8, u8>,
    /// `Account` (build 10210): per-player money keyed by 1-based `player_id`.
    pub player_money: BTreeMap<u8, i32>,
    /// `ForceCam` (`mp_forcecamera`, `mp_forcechasecam`, `mp_fadetoblack`).
    pub force_cam: Option<(u8, u8, u8)>,
    /// `ADStop`: the server has switched the auto director off. The shell takes it over into
    /// `spec_autodirector_internal`.
    pub director_stopped: bool,
    /// Count of `ReqState` messages received.
    pub req_state_count: u32,
    pub screen_fade: Option<ScreenFade>,
    pub screen_shake: ScreenShake,
    pub scenario: Option<ScenarioIcon>,
    /// Monotonic counter incremented on every `Scenario` user message.
    pub scenario_seq: u32,
    /// Client time the most recent `Scenario` user message arrived.
    pub scenario_received_at: f64,
    /// `Geiger` radiation distance byte (`range / 4`; `0` or `>= 250` = silent).
    pub geiger_range: u8,
    /// `Train` message byte (`0` off, `n` draws frame `n - 1` of `sprites/%d_train.spr`).
    pub train_speed: u8,
    /// `BotProgress` bar (`CSProgressBar`), `None` while hidden.
    pub bot_progress: Option<crate::cz_hud::BotProgress>,
    /// `Tutor*` window state (gated off in stock cstrike, see [`crate::cz_hud::TutorHud`]).
    pub tutor: crate::cz_hud::TutorHud,
    pub night_vision: bool,
    pub flashlight_on: bool,
    pub flash_battery: u8,
    pub fog: Option<FogState>,
    pub weather: u8,
    pub lightstyles: [String; 64],
    pub custom_decals: HashMap<u8, CustomDecalInfo>,
    /// Validated `!MD5<hex>` player spray WADs cached in memory by MD5 digest.
    pub custom_sprays: BTreeMap<[u8; 16], Vec<u8>>,
    pub static_entities: Vec<SpawnStaticMsg>,
    pub screen_texts: ScreenTexts,
    /// The time of the last picture (`gHUD.m_flTime`); `None` before the first one.
    pub clock: Option<f64>,
    /// The time of the picture before: what the lists the shell empties when it draws count from.
    pub message_time: f64,
    pub server_weapon_anim: Option<ViewAnim>,
    /// Messages nothing here models, in order of arrival.
    pub unknown_messages: VecDeque<UnknownUserMsg>,
    /// How many of them came, kept or not.
    pub unknown_total: u64,
    /// `InitHUD` arrived (the server's sign-on messages start with it).
    pub initialized: bool,
    /// The server has the list of `autobuy.txt` (`rebuy.txt`): cleared by `InitHUD`, so that the
    /// next `autobuy` (`rebuy`) sends it.
    pub autobuy_list_sent: bool,
    pub rebuy_list_sent: bool,
    pub hud_resets: u32,
    /// `gHUD.m_iIntermission`: `svc_intermission` arrived (the map is over); reset by the next
    /// `svc_serverinfo` with the rest of the HUD.
    pub intermission: bool,
    /// `cl.intermission`: 0 none, 1 `svc_intermission`, 2 `svc_finale`, 3 `svc_cutscene`.
    pub intermission_kind: u8,
    /// `ShadowIdx` (client.dll `0x10051cd0` stores it in `dword_1012E974`): the model index of
    /// `sprites/shadow_circle.spr` the ground shadow quads are drawn with; `0` until it arrives.
    pub shadow_index: i32,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            user_messages: BTreeMap::new(),
            health: 100,
            health_told: false,
            armor: 0,
            armor_told: false,
            armor_type: 0,
            money: 0,
            money_change: 0,
            money_change_seq: 0,
            money_flash: false,
            blink_account: 0,
            blink_account_seq: 0,
            current_weapon: None,
            current_weapon_seq: 0,
            clips: BTreeMap::new(),
            ammo: BTreeMap::new(),
            weapons: BTreeMap::new(),
            pickups: VecDeque::new(),
            fov: 0,
            hidden: 0,
            crosshair: 0,
            item_status: 0,
            round_time: 0,
            round_time_at: 0.0,
            round_clock: None,
            round_clock_before: None,
            round_time_new: false,
            timer_visible: true,
            status_icons: StatusIcons::default(),
            status_bar: StatusBar::default(),
            last_player: 0,
            players: BTreeMap::new(),
            team_scores: BTreeMap::new(),
            deaths: VecDeque::new(),
            died: BTreeMap::new(),
            chat: VecDeque::new(),
            text: VecDeque::new(),
            center_print: None,
            audio: VecDeque::new(),
            player_blinks: BTreeMap::new(),
            talking: BTreeSet::new(),
            reload_sounds: VecDeque::new(),
            radar: BTreeMap::new(),
            hostages: BTreeMap::new(),
            hostages_killed: VecDeque::new(),
            bomb: None,
            bomb_blink: Blink::default(),
            bar: None,
            menu: None,
            vgui_menu: None,
            vgui_waiting: VecDeque::new(),
            buy_closed: false,
            motd: String::new(),
            motd_complete: false,
            motd_title: String::new(),
            spec_help_closed: false,
            server_name: String::new(),
            damage: None,
            damage_history: VecDeque::new(),
            damage_seq: 0,
            hud_texts: VecDeque::new(),
            allow_spec: false,
            spec_health: None,
            spectator_updates: 0,
            player_health: BTreeMap::new(),
            seen_health: BTreeMap::new(),
            player_fov: BTreeMap::new(),
            player_money: BTreeMap::new(),
            force_cam: None,
            director_stopped: false,
            req_state_count: 0,
            screen_fade: None,
            screen_shake: ScreenShake::default(),
            scenario: None,
            scenario_seq: 0,
            scenario_received_at: 0.0,
            geiger_range: 0,
            train_speed: 0,
            bot_progress: None,
            tutor: crate::cz_hud::TutorHud::default(),
            night_vision: false,
            flashlight_on: false,
            // The icon is red until the server tells the charge.
            flash_battery: 0,
            fog: None,
            weather: 0,
            lightstyles: default_lightstyles(),
            custom_decals: HashMap::new(),
            custom_sprays: BTreeMap::new(),
            static_entities: Vec::new(),
            screen_texts: ScreenTexts::default(),
            clock: None,
            message_time: 0.0,
            server_weapon_anim: None,
            unknown_messages: VecDeque::new(),
            unknown_total: 0,
            initialized: false,
            autobuy_list_sent: true,
            rebuy_list_sent: true,
            hud_resets: 0,
            intermission: false,
            shadow_index: 0,
            intermission_kind: 0,
        }
    }
}

/// The longest prefix of `text` of at most `max` bytes that ends on a character boundary.
fn truncated(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// A centre print of the engine (hw.dll 0x1024d070), which ends its lines with line feeds, for
/// [`HudState::center_print`], where a carriage return does (client.dll 0x10058d60).
fn engine_lines(text: &str) -> String {
    text.replace('\r', "").replace('\n', "\r")
}

fn push_bounded<T>(log: &mut VecDeque<T>, entry: T) {
    if log.len() >= LOG_CAPACITY {
        log.pop_front();
    }
    log.push_back(entry);
}

/// A `DRC_CMD_MESSAGE` (client.dll 0x10054b70): the effect, the colour as `0x00RRGGBB`, six floats
/// and the text. Both colours are the same.
fn decode_director_text(bytes: &[u8]) -> Option<ScreenText> {
    if bytes.len() < 31 || bytes[0] != cs_proto48::messages::drc::CMD_MESSAGE {
        return None;
    }
    let color = [bytes[4], bytes[3], bytes[2]];
    let float = |n: usize| {
        let at = 6 + n * 4;
        f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    let text = bytes[30..].split(|&b| b == 0).next().unwrap_or_default();
    Some(ScreenText {
        position: [float(0), float(1)],
        effect: bytes[1],
        color1: color,
        color2: color,
        fadein: float(2),
        fadeout: float(3),
        holdtime: float(4),
        fxtime: float(5),
        text: String::from_utf8_lossy(text).into_owned(),
    })
}

impl HudState {
    /// Opens a window, or lets it wait until the one that is open closes. One that is open or
    /// waits already stays as it is, and the end of a map leaves only the message of the day
    /// (client.dll 0x100ab5b0).
    pub fn show_vgui_menu(&mut self, menu: VguiMenuState) {
        let known = |m: &VguiMenuState| m.menu_id == menu.menu_id;
        if self.intermission && menu.menu_id != VGUI_MENU_MOTD {
            return;
        }
        if self.vgui_menu.is_none() {
            self.vgui_menu = Some(menu);
            self.name_message_window();
        } else if !self.vgui_menu.iter().chain(&self.vgui_waiting).any(known) {
            self.vgui_waiting.push_back(menu);
        }
    }

    /// The open window closes, and the next one opens (client.dll 0x100ab0a0).
    pub fn close_vgui_menu(&mut self) {
        let help = |menu: &VguiMenuState| menu.menu_id == VGUI_MENU_SPEC_HELP;
        self.spec_help_closed |= self.vgui_menu.as_ref().is_some_and(help);
        self.vgui_menu = self.vgui_waiting.pop_front();
        self.name_message_window();
    }

    /// The message of the day takes its title when it opens, not when it comes (client.dll
    /// 0x100aa640).
    fn name_message_window(&mut self) {
        if (self.vgui_menu.as_ref()).is_some_and(|menu| menu.menu_id == VGUI_MENU_MOTD) {
            self.motd_title = self.server_name.clone();
        }
    }

    /// Every window closes (client.dll 0x1002e3f0).
    pub fn close_vgui_menus(&mut self) {
        self.vgui_menu = None;
        self.vgui_waiting.clear();
    }

    /// The map is over: the windows close for the scoreboard (client.dll 0x10053e80).
    fn begin_intermission(&mut self, kind: u8) {
        if !self.intermission {
            self.close_vgui_menus();
        }
        self.intermission = true;
        self.intermission_kind = kind;
    }

    /// `gHUD.m_iFOV` (client.dll `0x10051be0`, `0x100545a0`): the scope, the crosshair, the gun and
    /// the mouse follow it at once, the picture of the world one frame later.
    pub fn field_of_view(&self, default_fov: f32) -> i32 {
        match (self.fov, default_fov as i32) {
            (0, 0) => 90,
            (0, default) => default,
            (fov, _) => i32::from(fov),
        }
    }

    /// The scoreboard row of a player; a new one is dead once the server has sent `InitHUD`.
    fn player_row(&mut self, number: u8) -> &mut PlayerScore {
        let attrib = u8::from(self.initialized);
        self.players.entry(number).or_insert_with(|| PlayerScore {
            attrib,
            ..PlayerScore::default()
        })
    }

    /// `HUD_VoiceStatus` (client.dll `0x100477a0`) for the players (0-based) whose voice sounds:
    /// their radar dots blink. The end of a voice also ends a radio blink, and the last player
    /// slot never blinks.
    pub fn set_talking_players(&mut self, slots: &[u8], max_clients: u8) {
        let talking: BTreeSet<u8> = slots
            .iter()
            .map(|slot| slot.saturating_add(1))
            .filter(|&number| number < max_clients)
            .collect();
        for number in self.talking.difference(&talking) {
            self.player_blinks.remove(number);
        }
        for &number in talking.difference(&self.talking) {
            let blink = self.player_blinks.entry(number).or_default();
            blink.start(ENDLESS_BLINKS);
        }
        self.talking = talking;
    }

    /// Seconds the round has left now (`RoundTime` counts down on the client).
    pub fn round_seconds_left(&self, now: f64) -> f64 {
        if let Some((time, end)) = self.round_clock {
            return f64::from((end - time).max(0.0));
        }
        (f64::from(self.round_time) - (now - self.round_time_at)).max(0.0)
    }

    /// The seconds the bar of a spectator shows (client.dll `0x10035090`). `None`: no time at all,
    /// from the planting of a bomb until `ShowTimer` (`0x10050f90`).
    pub fn round_seconds_label(&self, now: f64) -> Option<u32> {
        if !self.timer_visible {
            return None;
        }
        Some(match self.round_clock_before {
            Some((time, end)) => (end - time).max(0.0) as u32,
            None if self.round_clock.is_some() => 0,
            None => self.round_seconds_left(now) as u32,
        })
    }

    /// The picture that is about to be drawn shows the client time `time`.
    pub fn draw_at(&mut self, time: f32) {
        let end = match self.round_clock {
            Some((_, end)) if !self.round_time_new => end,
            _ => f32::from(self.round_time) + time,
        };
        self.round_time_new = false;
        self.round_clock_before = self.round_clock.replace((time, end));
    }

    /// Reacts to one parsed svc message at client time `now`; messages that are not about the
    /// HUD are ignored.
    pub fn handle(&mut self, msg: &SvcMessage, now: f64) {
        match msg {
            SvcMessage::NewUserMsg(desc) => {
                self.user_messages.insert(
                    desc.id,
                    UserMessageInfo {
                        name: desc.name.clone(),
                        size: desc.size,
                    },
                );
            }
            SvcMessage::CenterPrint(text) => self.center_print = Some(engine_lines(text)),
            // hw.dll `0x101aa000` / `0x101a9fc0` / `0x101a9d60`: `cl.intermission` = 1 / 2 / 3; the
            // finale and cutscene texts go to `SCR_CenterPrint`.
            SvcMessage::Intermission => {
                self.begin_intermission(1);
            }
            SvcMessage::Finale(text) => {
                self.begin_intermission(2);
                self.center_print = Some(engine_lines(text));
            }
            SvcMessage::Cutscene(text) => {
                self.begin_intermission(3);
                self.center_print = Some(engine_lines(text));
            }
            SvcMessage::WeaponAnim { anim, body } => {
                self.server_weapon_anim = Some(ViewAnim {
                    sequence: i32::from(*anim),
                    body: i32::from(*body),
                });
            }
            SvcMessage::Director(bytes) => {
                let stamp = self.clock.unwrap_or(now);
                if let Some(text) = decode_director_text(bytes) {
                    self.screen_texts.director(text, stamp);
                }
            }
            SvcMessage::UserMsg { id, decoded, .. } => self.user_message(*id, decoded, now),
            // `CL_ParsePings`: slots are the engine's 0-based client indices, the scoreboard
            // (`ScoreInfo`/`TeamInfo` player ids) is 1-based.
            SvcMessage::Pings(pings) => {
                for &(slot, ping, loss) in pings {
                    let p = self.players.entry(slot.saturating_add(1)).or_default();
                    p.ping = ping;
                    p.loss = loss;
                }
            }
            _ => {}
        }
    }

    /// `CHudStatusBar::Draw` (client.dll `0x10065a30`) fills the spectator bars with the new line.
    fn count_status_bar(&mut self) {
        if self.status_bar.will_be_read() {
            self.spectator_updates = self.spectator_updates.wrapping_add(1);
        }
    }

    /// The next messages count from the picture that shows `time` (`CHud::Redraw`).
    fn drawn(&mut self, time: f64) {
        self.message_time = self.clock.replace(time).unwrap_or(0.0);
        if std::mem::take(&mut self.status_bar.changed) {
            // The health of whoever is in the crosshair counts as that of the player named last,
            // even when it is a hostage's.
            for part in self.status_bar.parts(&self.status_bar.format) {
                match part {
                    StatusPart::Player(number) => self.last_player = number,
                    StatusPart::Number(health) => {
                        self.seen_health.insert(self.last_player, i32::from(health));
                    }
                    _ => {}
                }
            }
        }
    }

    /// `MsgFunc_Money` (client.dll `0x10046530`).
    pub fn set_money(&mut self, amount: i32, flash: bool) {
        self.money_change = amount.wrapping_sub(self.money);
        self.money = amount;
        self.money_flash = flash && self.money_change != 0;
        if self.money_change != 0 {
            self.money_change_seq = self.money_change_seq.wrapping_add(1);
        }
    }

    fn user_message(&mut self, msg_id: u8, msg: &CsUserMsg, now: f64) {
        // Most elements of the HUD take the time of the last picture (`gHUD.m_flTime`, client.dll
        // `0x10117b6c`), not the time the message came.
        let stamp = self.clock.unwrap_or(now);
        match msg {
            CsUserMsg::Health(h) => {
                self.health = *h;
                self.health_told = true;
            }
            CsUserMsg::Battery(a) => {
                // client.dll 0x100472e0: the helmet goes with the armor.
                if self.armor != *a && *a <= 0 {
                    self.armor_type = 0;
                }
                self.armor = *a;
                self.armor_told = true;
            }
            CsUserMsg::ArmorType(t) => self.armor_type = *t,
            CsUserMsg::Money { amount, flash } => self.set_money(*amount, *flash),
            CsUserMsg::BlinkAcct(n) => {
                self.blink_account = *n;
                if *n > 0 {
                    self.blink_account_seq = self.blink_account_seq.wrapping_add(1);
                }
            }
            CsUserMsg::CurWeapon {
                is_active,
                weapon_id,
                clip_ammo,
            } => {
                if *weapon_id != 0xFF {
                    self.clips.insert(*weapon_id, *clip_ammo);
                }
                if *is_active {
                    self.current_weapon_seq = self.current_weapon_seq.wrapping_add(1);
                    self.current_weapon = Some(CurrentWeapon {
                        is_active: *is_active,
                        weapon_id: *weapon_id,
                        clip: *clip_ammo,
                    });
                    // That of the weapon takes the place of the free look's.
                    self.crosshair = 0;
                }
                // Nothing takes `m_pWeapon` away again (client.dll 0x100462a0): without a weapon
                // the hide flags or the missing suit clear the ammo and the crosshair.
            }
            CsUserMsg::AmmoX { ammo_id, amount } => {
                self.ammo.insert(*ammo_id, *amount);
            }
            CsUserMsg::WeaponList {
                name,
                ammo1_type,
                ammo1_max,
                ammo2_type,
                ammo2_max,
                slot,
                position,
                weapon_id,
                flags,
            } => {
                self.weapons.insert(
                    *weapon_id,
                    WeaponInfo {
                        name: name.clone(),
                        ammo1_type: *ammo1_type,
                        ammo1_max: *ammo1_max,
                        ammo2_type: *ammo2_type,
                        ammo2_max: *ammo2_max,
                        slot: *slot,
                        position: *position,
                        weapon_id: *weapon_id,
                        flags: *flags,
                    },
                );
            }
            CsUserMsg::WeapPickup(weapon) => {
                push_bounded(&mut self.pickups, PickupKind::Weapon { weapon_id: *weapon })
            }
            CsUserMsg::AmmoPickup { ammo_id, amount } => push_bounded(
                &mut self.pickups,
                PickupKind::Ammo {
                    ammo_id: *ammo_id,
                    amount: *amount,
                },
            ),
            CsUserMsg::ItemPickup(name) => push_bounded(
                &mut self.pickups,
                PickupKind::Item {
                    classname: name.clone(),
                },
            ),
            CsUserMsg::SetFov(fov) => self.fov = *fov,
            CsUserMsg::HideWeapon(bits) => {
                self.hidden = *bits;
                // The crosshair of the free look goes, or that of the weapon takes its place, but
                // not while the weapons are hidden (client.dll 0x10046410).
                if bits & 0x40 != 0 || bits & 5 == 0 {
                    self.crosshair = 0;
                }
            }
            CsUserMsg::Crosshair(c) => self.crosshair = *c,
            CsUserMsg::ItemStatus(s) => self.item_status = *s,
            CsUserMsg::RoundTime(t) => {
                self.round_time = *t;
                self.round_time_at = now;
                self.round_time_new = true;
            }
            CsUserMsg::ShowTimer => self.timer_visible = true,
            CsUserMsg::StatusIcon {
                status,
                sprite_name,
                color,
            } => {
                if *status == 0 {
                    self.status_icons.remove(sprite_name);
                } else {
                    self.status_icons.set(
                        sprite_name,
                        StatusIcon {
                            status: *status,
                            color: *color,
                        },
                    );
                }
            }
            CsUserMsg::StatusText { line, text } => {
                self.status_bar.set_text(*line, text);
                self.count_status_bar();
            }
            CsUserMsg::StatusValue { index, value } => {
                self.status_bar.set_value(*index, *value);
                self.count_status_bar();
            }
            CsUserMsg::ScoreInfo {
                player_id,
                frags,
                deaths,
                class_id,
                team_id,
            } => {
                let p = self.player_row(*player_id);
                p.frags = *frags;
                p.deaths = *deaths;
                p.class_id = *class_id;
                p.team_id = *team_id;
            }
            CsUserMsg::ScoreAttrib { player_id, flags } => {
                self.player_row(*player_id).attrib = *flags;
            }
            CsUserMsg::TeamInfo {
                player_id,
                team_name,
            } => {
                self.player_row(*player_id).team = team_name.clone();
            }
            CsUserMsg::TeamScore { team_name, score } => {
                if self.team_scores.len() < MAX_TEAM_SCORES
                    || self.team_scores.contains_key(team_name)
                {
                    self.team_scores.insert(team_name.clone(), *score);
                }
            }
            CsUserMsg::DeathMsg {
                killer_id,
                victim_id,
                headshot,
                weapon,
            } => {
                self.died.insert(*victim_id, stamp);
                let team = |id: &u8| self.players.get(id).map_or(0, PlayerScore::team_number);
                let (killer_team, victim_team) = (team(killer_id), team(victim_id));
                if *victim_id != 0 {
                    // client.dll 0x10031ef0: dead, without the bomb and the kit.
                    let row = self.player_row(*victim_id);
                    row.attrib = (row.attrib | 1) & !(2 | 8);
                }
                push_bounded(
                    &mut self.deaths,
                    DeathNotice {
                        killer: *killer_id,
                        victim: *victim_id,
                        headshot: *headshot,
                        weapon: weapon.clone(),
                        killer_team,
                        victim_team,
                        ..DeathNotice::default()
                    },
                );
            }
            CsUserMsg::SayText {
                sender_id,
                text,
                params,
            } => push_bounded(
                &mut self.chat,
                ChatLine {
                    sender: *sender_id,
                    text: text.clone(),
                    params: params.clone(),
                },
            ),
            CsUserMsg::TextMsg {
                dest,
                message,
                params,
            } => {
                // `HUD_PRINTCENTER`: the line is the centre print.
                if *dest == 4 {
                    self.center_print = Some(message.clone());
                }
                push_bounded(
                    &mut self.text,
                    TextLine {
                        dest: *dest,
                        message: message.clone(),
                        params: params.clone(),
                    },
                );
            }
            CsUserMsg::SendAudio {
                sender_id,
                audio_code,
                pitch,
            } => {
                if *sender_id > 0 {
                    self.player_blinks
                        .entry(*sender_id)
                        .or_default()
                        .start(RADIO_BLINKS);
                }
                push_bounded(&mut self.audio, (*sender_id, audio_code.clone(), *pitch));
            }
            CsUserMsg::ReloadSound { volume, kind } => {
                push_bounded(&mut self.reload_sounds, (*volume, *kind));
            }
            CsUserMsg::Radar { player_id, origin } => {
                self.radar.insert(*player_id, *origin);
            }
            CsUserMsg::HostagePos {
                flag,
                hostage_id,
                origin,
            } => {
                // client.dll 0x100534d0: the flag starts the dot, later positions only move it.
                if *hostage_id <= MAX_HOSTAGE_ID {
                    let dot = self.hostages.entry(*hostage_id).or_default();
                    dot.origin = *origin;
                    dot.killed = false;
                    if *flag == 1 {
                        dot.blink.start(ENDLESS_BLINKS);
                    }
                }
            }
            CsUserMsg::HostageK(hostage) => {
                if *hostage <= MAX_HOSTAGE_ID {
                    let dot = self.hostages.entry(*hostage).or_default();
                    dot.killed = true;
                    dot.blink.hurry(KILLED_HOSTAGE_BLINKS);
                }
                push_bounded(&mut self.hostages_killed, *hostage);
            }
            CsUserMsg::BombDrop { origin, planted } => {
                self.bomb = Some((*origin, *planted));
                self.bomb_blink.start(ENDLESS_BLINKS);
                if *planted {
                    self.timer_visible = false;
                }
            }
            CsUserMsg::BombPickup => {
                self.bomb = None;
                self.bomb_blink = Blink::default();
            }
            CsUserMsg::BarTime(duration) => {
                self.bar = (*duration != 0).then_some(BarState {
                    duration: *duration,
                    start_percent: 0,
                    started_at: now,
                });
            }
            CsUserMsg::BarTime2 {
                duration,
                start_percent,
            } => {
                self.bar = (*duration != 0).then_some(BarState {
                    duration: *duration,
                    start_percent: *start_percent,
                    started_at: now,
                });
            }
            CsUserMsg::ShowMenu {
                keys_bitmask,
                display_time,
                multipart,
                text,
            } => {
                // A multipart menu continues the text of the one before it (assumption: the
                // `multipart` byte means more follows, as in the original HUD).
                match &mut self.menu {
                    Some(menu) if menu.multipart => {
                        if menu.text.len() + text.len() <= MAX_MENU_BYTES {
                            menu.text.push_str(text);
                        }
                        menu.keys = *keys_bitmask;
                        menu.display_time = *display_time;
                        menu.multipart = *multipart;
                    }
                    _ => {
                        self.menu = Some(MenuState {
                            keys: *keys_bitmask,
                            display_time: *display_time,
                            multipart: *multipart,
                            text: truncated(text, MAX_MENU_BYTES),
                        });
                    }
                }
                if self
                    .menu
                    .as_ref()
                    .is_some_and(|m| !m.multipart && (m.keys == 0 || m.text.is_empty()))
                {
                    self.menu = None;
                }
            }
            CsUserMsg::VguiMenu {
                menu_id,
                keys_bitmask,
                time,
                multipart,
                name,
            } => {
                self.show_vgui_menu(VguiMenuState {
                    menu_id: *menu_id,
                    keys: *keys_bitmask,
                    time: *time,
                    multipart: *multipart,
                    name: name.clone(),
                });
            }
            CsUserMsg::BuyClose => {
                // Only the graphical buy menu closes (client.dll 0x10051760). For its text menu the
                // server sends `slot10`.
                self.buy_closed = true;
                if (self.vgui_menu.as_ref()).is_some_and(|menu| menu.menu_id == VGUI_MENU_BUY) {
                    self.close_vgui_menu();
                }
            }
            CsUserMsg::Motd { finished, text } => {
                if self.motd_complete {
                    // A new MOTD starts over.
                    self.motd.clear();
                    self.motd_complete = false;
                }
                let bytes = |c: char| {
                    if raw_byte(c).is_some() {
                        1
                    } else {
                        c.len_utf8()
                    }
                };
                let have: usize = self.motd.chars().map(bytes).sum();
                let mut room = MAX_MOTD_BYTES.saturating_sub(have);
                self.motd.extend(text.chars().take_while(|c| {
                    let fits = bytes(*c) <= room;
                    room = room.saturating_sub(bytes(*c));
                    fits
                }));
                self.motd_complete = *finished;
                // Every whole one opens the window, so a plugin can show its own (client.dll
                // 0x100acb30).
                if *finished {
                    self.show_vgui_menu(VguiMenuState::window(VGUI_MENU_MOTD));
                }
            }
            CsUserMsg::ServerName(n) => self.server_name = n.clone(),
            CsUserMsg::Damage {
                armor_damage,
                health_damage,
                damage_bits,
                origin,
            } => {
                let d = DamageState {
                    armor: *armor_damage,
                    health: *health_damage,
                    bits: *damage_bits,
                    origin: *origin,
                };
                self.damage = Some(d);
                self.damage_seq = self.damage_seq.wrapping_add(1);
                if d.health > 0 || d.armor > 0 || d.bits != 0 {
                    if self.damage_history.len() >= 8 {
                        self.damage_history.pop_front();
                    }
                    self.damage_history.push_back((d, stamp));
                }
            }
            CsUserMsg::HudText { text, style } | CsUserMsg::HudTextPro { text, style } => {
                if self.hud_texts.len() >= 16 {
                    self.hud_texts.pop_front();
                }
                self.hud_texts.push_back(HudTextEntry {
                    text: text.clone(),
                    args: Vec::new(),
                    style: *style,
                    source: if matches!(msg, CsUserMsg::HudText { .. }) {
                        HudTextSource::HudText
                    } else {
                        HudTextSource::HudTextArgs
                    },
                    received_at: stamp,
                });
            }
            CsUserMsg::HudTextArgs { text, style, args } => {
                if self.hud_texts.len() >= 16 {
                    self.hud_texts.pop_front();
                }
                self.hud_texts.push_back(HudTextEntry {
                    text: text.clone(),
                    args: args.clone(),
                    style: *style,
                    source: HudTextSource::HudTextArgs,
                    received_at: stamp,
                });
            }
            CsUserMsg::AllowSpec(allow) => {
                self.allow_spec = *allow;
            }
            CsUserMsg::SpecHealth(health) => {
                self.spectator_updates = self.spectator_updates.wrapping_add(1);
                let prev_target = self.spec_health.map_or(0, |(_, t)| t);
                self.spec_health = Some((*health, prev_target));
            }
            CsUserMsg::SpecHealth2 { health, target } => {
                self.spectator_updates = self.spectator_updates.wrapping_add(1);
                self.spec_health = Some((*health, *target));
            }
            CsUserMsg::HealthInfo { player_id, health } => {
                self.player_health.insert(*player_id, *health);
            }
            CsUserMsg::Account { player_id, amount } => {
                self.player_money.insert(*player_id, *amount);
            }
            CsUserMsg::ReqState => {
                self.req_state_count = self.req_state_count.wrapping_add(1);
            }
            CsUserMsg::ForceCam {
                forcecam,
                forcechasecam,
                fadetoblack,
            } => {
                self.force_cam = Some((*forcecam, *forcechasecam, *fadetoblack));
            }
            CsUserMsg::ScreenFade {
                duration,
                hold_time,
                flags,
                color,
            } => {
                self.screen_fade = Some(ScreenFade {
                    duration: *duration,
                    hold_time: *hold_time,
                    flags: *flags,
                    color: *color,
                    started_at: now,
                });
            }
            CsUserMsg::ScreenShake {
                amplitude,
                duration,
                frequency,
            } => {
                self.screen_shake
                    .message(*amplitude, *duration, *frequency, now);
            }
            CsUserMsg::Scenario {
                active,
                sprite,
                alpha,
                flash,
            } => {
                self.scenario_seq = self.scenario_seq.wrapping_add(1);
                self.scenario_received_at = stamp;
                self.scenario = active.then(|| ScenarioIcon {
                    sprite: sprite.clone(),
                    alpha: *alpha,
                    flash: *flash,
                });
            }
            CsUserMsg::NvgToggle(on) => self.night_vision = *on,
            CsUserMsg::Fog { color, density } => {
                self.fog = (*density > 0.0).then_some(FogState {
                    color: *color,
                    density: *density,
                });
            }
            CsUserMsg::Flashlight { on, battery } => {
                self.flashlight_on = *on;
                self.flash_battery = *battery;
            }
            CsUserMsg::FlashBat(battery) => {
                self.flash_battery = *battery;
            }
            CsUserMsg::ReceiveW(weather) => {
                self.weather = *weather;
            }
            CsUserMsg::Brass { .. } | CsUserMsg::ClCorpse { .. } => {}
            // `ResetHUD` starts a life over: what is drawn from the last one goes. The money is 0
            // until the server sends it (client.dll 0x100456b0); health and ammo stay (assumption).
            CsUserMsg::ResetHud => {
                self.hud_resets = self.hud_resets.saturating_add(1);
                self.spectator_updates = self.spectator_updates.wrapping_add(1);
                // `CHudAmmo::Reset` (client.dll 0x100456e0) keeps only the crosshair bit. A spawn
                // sends `HideWeapon` again, `fullupdate` does not.
                self.hidden &= 1 << 6;
                self.money = 0;
                self.money_change = 0;
                self.money_flash = false;
                self.pickups.clear();
                // `CHudNightVision::Reset` (client.dll 0x1005cf30): the overlay is switched off.
                self.night_vision = false;
                // `CHudFlashlight::Reset` (client.dll 0x1004a2d0): off until the next `Flashlight`.
                self.flashlight_on = false;
                self.bar = None;
                // `CHudMenu::Reset` (client.dll 0x1005cc70) forgets only the parts of a menu that
                // is not complete: an open menu stays, and so do the graphical menus. The centre
                // print, the fade and the shake are the engine's, which knows no reset.
                self.menu.take_if(|menu| menu.multipart);
                // `CHudScenarioStatus::Reset` (client.dll 0x10064e20).
                self.scenario = None;
                self.status_icons = StatusIcons::default();
                self.status_bar = StatusBar::default();
                self.geiger_range = 0;
                // `CHudMessage::Reset` (client.dll 0x100378f0) empties every slot. The centre
                // text of `TextMsg` is another element and stays.
                self.hud_texts.clear();
                self.screen_texts.clear();
                // `CHudTrain::Reset` is an empty slot and `VidInit` only drops the sprite
                // handle: `ResetHUD` does not clear the train indicator (client.dll 0x10069b50).
            }
            CsUserMsg::InitHud => {
                self.initialized = true;
                // client.dll 0x100ab060: no window outlives it.
                self.close_vgui_menus();
                // client.dll 0x10063ef0 and 0x10048250: what was said and who died before is gone.
                self.chat.clear();
                self.text.retain(|line| !matches!(line.dest, 3 | 5));
                self.deaths.clear();
                self.autobuy_list_sent = false;
                self.rebuy_list_sent = false;
                // client.dll 0x1005cbf0: nothing blinks, and all are dead until `ScoreAttrib`.
                self.player_blinks.clear();
                self.bomb_blink = Blink::default();
                self.hostages.clear();
                for row in self.players.values_mut() {
                    row.attrib |= 1;
                }
                self.hud_texts.clear();
                self.screen_texts.clear();
            }
            // client.dll `0x10051960`: what a watcher of HLTV hears of the health of a player, or
            // of everyone's for 0. Without the high bit it is the field of view.
            CsUserMsg::Hltv { client, flags } => {
                let whose = match client {
                    0 => 1..=32,
                    &one => one..=one,
                };
                if flags & 0x80 == 0 {
                    self.player_fov.extend(whose.map(|id| (id, *flags)));
                } else {
                    let health = i32::from(flags & 0x7F);
                    self.seen_health.extend(whose.map(|id| (id, health)));
                }
            }
            CsUserMsg::ViewMode
            | CsUserMsg::GameTitle(_)
            | CsUserMsg::GameMode(_)
            | CsUserMsg::Spectator { .. }
            | CsUserMsg::TaskTime { .. }
            | CsUserMsg::BotVoice { .. }
            | CsUserMsg::Location { .. } => {}
            CsUserMsg::ADStop => self.director_stopped = true,
            CsUserMsg::Geiger(range) => self.geiger_range = *range,
            CsUserMsg::Train(gear) => self.train_speed = *gear,
            CsUserMsg::VoiceMask { .. } => {}
            CsUserMsg::BotProgress { .. } => {
                let (_, payload) = cs_proto48::usermsg::encode_cs_usermsg(msg);
                crate::cz_hud::apply_bot_progress(&mut self.bot_progress, &payload);
            }
            CsUserMsg::ShadowIdx(index) => self.shadow_index = *index,
            CsUserMsg::Unknown { name, payload } => match name.as_str() {
                "Geiger" => {
                    if let Some(&range) = payload.first() {
                        self.geiger_range = range;
                    }
                }
                "Train" => {
                    if let Some(&gear) = payload.first() {
                        self.train_speed = gear;
                    }
                }
                "BotProgress" => {
                    crate::cz_hud::apply_bot_progress(&mut self.bot_progress, payload);
                }
                "TutorText" => self.tutor.text(payload),
                "TutorLine" => self.tutor.line(payload),
                "TutorState" => self.tutor.state(payload),
                "TutorClose" => self.tutor.close(payload),
                _ => {
                    self.unknown_total = self.unknown_total.saturating_add(1);
                    if self.unknown_messages.len() >= UNKNOWN_CAPACITY {
                        self.unknown_messages.pop_front();
                    }
                    self.unknown_messages.push_back(UnknownUserMsg {
                        id: msg_id,
                        name: name.clone(),
                        payload: payload.clone(),
                    });
                }
            },
        }
    }
}

/// The effects' world with the entities of the latest update, for the entries that stay with one.
struct EntityWorld<'a>(&'a FxEnv<'a>);

impl FxWorld for EntityWorld<'_> {
    fn frame_count(&self, model: &ModelRef) -> u32 {
        self.0.world.frame_count(model)
    }

    fn trace_line(&self, from: Vec3, to: Vec3) -> Option<FxTrace> {
        self.0.world.trace_line(from, to)
    }

    fn is_sprite(&self, model: &ModelRef) -> bool {
        self.0.world.is_sprite(model)
    }

    fn entity_origin(&self, entity: u16) -> Option<Vec3> {
        if entity == self.0.local_player {
            return Some(self.0.local_origin);
        }
        self.0.entities.get(&entity).map(|e| e.origin)
    }

    fn brush_bounds(&self, model: &ModelRef) -> Option<(Vec3, Vec3)> {
        self.0.world.brush_bounds(model)
    }

    fn fizz_source(&self, entity: u16) -> Option<FizzSource> {
        let e = self.0.entities.get(&entity)?;
        let (mins, maxs) = self.brush_bounds(&ModelRef::Precached(e.modelindex))?;
        Some(FizzSource {
            mins,
            maxs,
            yaw: e.angles.y,
            color: e.rendercolor,
        })
    }

    fn point_solid(&self, point: Vec3) -> bool {
        self.0.world.point_solid(point)
    }

    fn in_view(&self, model: &ModelRef, origin: Vec3) -> bool {
        self.0.world.in_view(model, origin)
    }
}

/// The state the effect modules build up from the svc stream.
#[derive(Debug, Clone)]
pub struct ClientEffects {
    pub events: EventQueue,
    pub tempents: TempEnts,
    pub sounds: SoundQueue,
    pub voice: VoiceQueue,
    pub hud: HudState,
    pub rng: FxRandom,
    /// How often the local player's guns fired (`g_iShotsFired`): one per event of a gun,
    /// whatever the magazine says.
    pub local_shots: u32,
    /// The time of the last shake update (the engine's `oldtime`).
    shake_last: f64,
    /// `max_smokepuffs` CVar value (default `120`).
    pub max_smokepuffs: usize,
    /// `fastsprites` CVar value (default `0`).
    pub fastsprites: u8,
    /// `max_shells` CVar value (default `120`): with this many shells in the last two seconds
    /// the other players' guns eject no more.
    pub max_shells: usize,
    /// When each of those shells was made.
    shell_times: VecDeque<f64>,
    /// The attachments of the local player's view model as it was last drawn. The shell of the
    /// next shot leaves from one of them.
    pub gun_attachments: Option<[Vec3; 4]>,
    /// The `gunsmoke` toggle (client.dll `0x1011c2a8`), off at the start.
    pub gun_smoke: bool,
    /// The last time [`ClientEffects::update`] ran, for the frame time of the next.
    last_update: Option<f64>,
    /// Counts [`ClientEffects::clear_effects`]: what else belongs to one server and one map goes
    /// when this changes, also if the next map has the same name.
    pub cleared: u32,
}

impl Default for ClientEffects {
    fn default() -> Self {
        Self {
            events: EventQueue::default(),
            tempents: TempEnts::default(),
            sounds: SoundQueue::default(),
            voice: VoiceQueue::default(),
            hud: HudState::default(),
            rng: FxRandom::default(),
            shake_last: 0.0,
            max_smokepuffs: 120,
            local_shots: 0,
            fastsprites: 0,
            max_shells: 120,
            shell_times: VecDeque::new(),
            gun_attachments: None,
            gun_smoke: false,
            last_update: None,
            cleared: 0,
        }
    }
}

impl ClientEffects {
    /// A fresh state whose random numbers follow `seed`.
    pub fn with_seed(seed: u64) -> Self {
        Self {
            rng: FxRandom::new(seed),
            ..Self::default()
        }
    }

    /// Update smoke cloud CVars (`max_smokepuffs`, `fastsprites`) from client settings.
    pub fn set_smoke_cvars(&mut self, max_smokepuffs: usize, fastsprites: u8) {
        self.max_smokepuffs = max_smokepuffs;
        self.fastsprites = fastsprites;
    }

    /// Update `cl_corpsestay` corpse retention duration in seconds.
    pub fn set_corpse_stay(&mut self, secs: f64) {
        self.tempents.corpse_stay = secs;
    }

    /// Forgets the effects of the map that ended (`CL_ClearEffects`); the HUD state stays.
    pub fn clear_effects(&mut self) {
        self.events.clear();
        self.tempents.clear();
        self.sounds.clear();
        self.voice.clear();
        self.last_update = None;
        self.cleared = self.cleared.wrapping_add(1);
    }

    /// One parsed svc message. Events are queued and temp entities spawned at once; the events
    /// fire in [`ClientEffects::update`].
    pub fn handle(&mut self, msg: &SvcMessage, env: &FxEnv) {
        match msg {
            // A new server: the effects of the old map and the HUD of the old game go.
            SvcMessage::ServerInfo(_) => {
                self.clear_effects();
                self.hud = HudState::default();
            }
            SvcMessage::Event(_) | SvcMessage::EventReliable { .. } => {
                self.events.handle(msg, env);
            }
            SvcMessage::TempEntity { te_type, raw } => {
                // A payload the reader cannot decode was already consumed by the stream
                // parser; nothing is spawned for it.
                match TempEffect::parse(*te_type, raw) {
                    Ok(TempEffect::TextMessage {
                        channel,
                        x,
                        y,
                        effect,
                        color1,
                        color2,
                        fadein,
                        fadeout,
                        holdtime,
                        fxtime,
                        text,
                    }) => {
                        let seconds = |time: u16| f32::from(time) / 256.0;
                        let text = ScreenText {
                            position: [x, y].map(|at| f32::from(at) / 8192.0),
                            effect,
                            color1: [color1[0], color1[1], color1[2]],
                            color2: [color2[0], color2[1], color2[2]],
                            fadein: seconds(fadein),
                            fadeout: seconds(fadeout),
                            holdtime: seconds(holdtime),
                            fxtime: seconds(fxtime.unwrap_or(0)),
                            text,
                        };
                        let stamp = self.hud.clock.unwrap_or(env.time);
                        self.hud.screen_texts.channel(channel, text, stamp);
                    }
                    Ok(effect) => self.tempents.spawn_effect(
                        &effect,
                        env.time,
                        env.precache,
                        &EntityWorld(env),
                        &mut self.rng,
                        &mut self.sounds,
                    ),
                    Err(_) => {}
                }
            }
            SvcMessage::Sound(_)
            | SvcMessage::SpawnStaticSound(_)
            | SvcMessage::StopSound(_)
            | SvcMessage::SoundFade(_)
            | SvcMessage::RoomType(_)
            | SvcMessage::CdTrack { .. } => self.sounds.handle_with_local(
                msg,
                env.precache,
                (env.local_player > 0).then_some(env.local_player),
                env.prediction_active,
            ),
            SvcMessage::VoiceInit { codec, quality } => {
                self.voice.push(VoiceEvent::Init {
                    codec: codec.clone(),
                    quality: *quality,
                });
            }
            // The empty frame the server sends the speaker for its own (the loopback
            // acknowledgement) has nothing to play.
            SvcMessage::VoiceData { data, .. } if data.is_empty() => {}
            SvcMessage::VoiceData { player_slot, data } => {
                self.voice.push(VoiceEvent::Data {
                    player_slot: *player_slot,
                    data: data.clone(),
                });
            }
            SvcMessage::NewUserMsg(_)
            | SvcMessage::CenterPrint(_)
            | SvcMessage::WeaponAnim { .. }
            | SvcMessage::Pings(_)
            | SvcMessage::Intermission
            | SvcMessage::Finale(_)
            | SvcMessage::Cutscene(_)
            | SvcMessage::Director(_) => self.hud.handle(msg, env.time),
            SvcMessage::LightStyle { index, pattern } => {
                if let Some(slot) = self.hud.lightstyles.get_mut(usize::from(*index)) {
                    *slot = pattern.clone();
                }
            }
            SvcMessage::Particle(p) => {
                self.tempents.spawn_particle_msg(p);
            }
            SvcMessage::SpawnStatic(ent) => {
                if self.hud.static_entities.len() < 1024 {
                    self.hud.static_entities.push(**ent);
                }
            }
            SvcMessage::Customization(CustomizationMsg {
                player,
                res_type,
                filename,
                flags,
                md5,
                ..
            }) => {
                if *res_type == crate::resources::res_type::DECAL {
                    self.hud.custom_decals.insert(
                        *player,
                        CustomDecalInfo {
                            player: *player,
                            filename: filename.clone(),
                            flags: *flags,
                            md5: *md5,
                        },
                    );
                }
            }
            SvcMessage::UserMsg { decoded, .. } => {
                if let CsUserMsg::Brass {
                    origin,
                    left,
                    velocity,
                    rotation,
                    model_index,
                    sound_type,
                    player_id,
                    ..
                } = decoded
                    && self.count_shell(env.time)
                {
                    self.tempents.spawn_brass(
                        *origin,
                        *left,
                        *velocity,
                        *rotation,
                        *model_index,
                        *sound_type,
                        *player_id,
                        env.local_player,
                        env.right_hand,
                        env.time,
                        env.precache,
                        env.world,
                        &mut self.rng,
                    );
                }
                if let CsUserMsg::ClCorpse {
                    model,
                    origin,
                    angles,
                    time_diff,
                    sequence,
                    body,
                    team,
                    player_id,
                } = decoded
                {
                    let stay = self.tempents.corpse_stay;
                    let corpse = Corpse {
                        model: model.clone(),
                        path: None,
                        team: *team,
                        player_id: *player_id,
                        sequence: i32::from(*sequence),
                        animtime: env.time + f64::from(*time_diff) / 100.0,
                        stay_until: self.hud.clock.unwrap_or(env.time) + stay,
                    };
                    self.tempents.spawn_corpse(
                        corpse,
                        Vec3::from_array(origin.map(|v| v as f32 / 128.0)),
                        *angles,
                        *body,
                        stay,
                        env.world,
                        env.time,
                    );
                }
                self.hud.handle(msg, env.time);
            }
            _ => {}
        }
    }

    /// `CL_TempEntUpdate` and `CL_FireEvents`, which the engine runs in this order right before
    /// drawing a frame (`hw.dll` `0x1019d660`): steps the temp entities by the time since the
    /// last call, then fires the events whose time has come and applies what they do to the temp
    /// entities and the sound queue. An entity an event makes is first drawn in the next frame.
    /// Returns the events that fired, for the shell to play the view-model animation, the muzzle
    /// flash and the bullets' impacts.
    pub fn update(&mut self, env: &FxEnv, gravity: f32) -> Vec<FiredEvent> {
        // Engine screen shake (`sub_10231250`), once per frame.
        let shake_frametime = match env.oldtime {
            Some(old) => (env.time - old).max(0.0),
            None if self.shake_last > 0.0 => (env.time - self.shake_last).max(0.0),
            None => 0.0,
        };
        self.shake_last = env.time;
        self.hud
            .screen_shake
            .update(env.time, shake_frametime, &mut self.rng);

        let frametime = env
            .oldtime
            .or(self.last_update)
            .map_or(0.0, |t| (env.time - t).max(0.0) as f32);
        self.last_update = Some(env.time);
        let clock = TempEntClock {
            time: env.time,
            frametime,
            gravity,
        };
        self.tempents
            .update(clock, &EntityWorld(env), &mut self.rng, &mut self.sounds);

        let fired = self.events.fire_due(env, &mut self.rng);
        for ev in &fired {
            match &ev.fx {
                EventFx::Weapon(fx) => {
                    if fx.local {
                        self.local_shots = self.local_shots.wrapping_add(1);
                        self.smoke_the_gun(fx, ev, env);
                    }
                    if let Some(shell) = &fx.shell {
                        self.eject(shell, env);
                    }
                    if let Some(sound) = &fx.sound {
                        self.sounds.push(SoundCommand::Start(sound.clone()));
                    }
                }
                // `EV_Knife` plays no sound (the server emits the slash).
                EventFx::Knife { .. } => {}
                EventFx::Vehicle(command) => self.sounds.push(command.clone()),
                EventFx::DecalReset => {
                    self.tempents.clear_round();
                }
                EventFx::CreateSmoke { first: true, args } => {
                    self.tempents.spawn_smoke_clouds(
                        args.origin,
                        env.world,
                        &mut self.rng,
                        env.time,
                    );
                }
                EventFx::CreateSmoke { first: false, args } => {
                    self.tempents.spawn_smoke_follow_up(
                        args,
                        SmokeCloudConfig {
                            light_smoke: args.bparam1 != 0,
                            max_smokepuffs: self.max_smokepuffs,
                            fastsprites: self.fastsprites,
                        },
                        env.world,
                        &mut self.rng,
                        env.time,
                    );
                }
                EventFx::Unhandled => {}
            }
        }
        self.tempents
            .update_smoke(clock, &EntityWorld(env), &mut self.rng);
        self.step_geiger(env.local_player, env.local_origin);
        let last = self.hud.clock.unwrap_or(env.time);
        self.hud.screen_texts.step(env.time, last);
        self.hud.drawn(env.time);
        fired
    }

    /// Counts a shell made now; `false` when there are `max_shells` of the last two seconds.
    fn count_shell(&mut self, now: f64) -> bool {
        while self
            .shell_times
            .front()
            .is_some_and(|t| !(0.0..=2.0).contains(&(now - t)))
        {
            self.shell_times.pop_front();
        }
        let room = self.shell_times.len() < self.max_shells;
        if room {
            self.shell_times.push_back(now);
        }
        room
    }

    /// The smoke of a shot of the gun on the screen, with `gunsmoke`. There is none before a view
    /// model was drawn.
    fn smoke_the_gun(&mut self, fx: &WeaponFireFx, ev: &FiredEvent, env: &FxEnv) {
        let Some(attachments) = self.gun_attachments.filter(|_| self.gun_smoke) else {
            return;
        };
        let cfg = SmokeCloudConfig {
            light_smoke: false,
            max_smokepuffs: self.max_smokepuffs,
            fastsprites: self.fastsprites,
        };
        let velocity = ev.velocity;
        for puff in smoke_of_shot(fx, &ev.args, velocity, &attachments, &mut self.rng) {
            self.tempents
                .spawn_retail_smoke(puff, cfg, env.world, &mut self.rng, env.time);
        }
    }

    /// `EV_EjectBrass`: the local player's shells are always made, and count like the others.
    fn eject(&mut self, shell: &crate::events::ShellEject, env: &FxEnv) {
        if !self.count_shell(env.time) && shell.attachment.is_none() {
            return;
        }
        let origin = shell
            .attachment
            .zip(self.gun_attachments)
            .and_then(|(i, at)| at.get(i).copied())
            .unwrap_or(shell.origin);
        self.tempents
            .spawn_shell(shell, origin, env.world, &mut self.rng, env.time);
    }

    /// The Geiger counter (`CHudGeiger::Draw`, `client.dll:0x1004d3c0`), once per drawn frame: the
    /// nearer the radiation, the likelier each of two throws of the dice gives a click. The clicks
    /// are `player/geiger1.wav` to `3.wav` on the item channel of the player looked through.
    fn step_geiger(&mut self, viewer: u16, eye: Vec3) {
        let range = u32::from(self.hud.geiger_range) * 4;
        if range == 0 || range > 999 {
            return;
        }
        // Chance out of 128 per throw, loudness, and whether the third click can come.
        let (chance, loudness, third) = match range {
            801.. => (0, 0.0, false),
            601..=800 => (2, 0.4, false),
            501..=600 => (4, 0.5, false),
            401..=500 => (8, 0.6, true),
            301..=400 => (8, 0.7, true),
            201..=300 => (28, 0.78, true),
            151..=200 => (40, 0.8, true),
            101..=150 => (60, 0.85, true),
            76..=100 => (80, 0.9, true),
            51..=75 => (90, 0.95, false),
            _ => (95, 1.0, false),
        };
        let volume = self.rng.long(0, 127) as f32 * loudness / 255.0 + 0.25;
        if self.rng.long(0, 127) < chance || self.rng.long(0, 127) < chance {
            let mut pick = 1 + self.rng.long(0, 1);
            if third {
                pick += self.rng.long(0, 1);
            }
            // `pfnPlaySoundByName` (`hw.dll:0x10195870`): attenuation 1.
            self.sounds.push(SoundCommand::Start(SoundStart::by_name(
                &format!("player/geiger{pick}.wav"),
                viewer,
                chan::ITEM,
                eye,
                volume,
                1.0,
                PITCH_NORM,
            )));
        }
    }

    /// The decals, lights, beams and particle bursts asked for since the last call.
    pub fn take_render_effects(&mut self) -> Vec<RenderEffect> {
        self.tempents.take_effects()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempents::NoWorld;
    use cs_proto48::usermsg::UserMsgDesc;

    fn um(name: &str, decoded: CsUserMsg) -> SvcMessage {
        SvcMessage::UserMsg {
            id: 70,
            name: name.to_string(),
            decoded,
        }
    }

    /// What the Geiger counter plays over `frames` drawn frames at one range byte.
    fn geiger_clicks(range: u8, frames: usize) -> Vec<SoundStart> {
        let mut fx = ClientEffects::default();
        fx.hud.geiger_range = range;
        let mut clicks = Vec::new();
        for _ in 0..frames {
            fx.step_geiger(3, Vec3::new(1.0, 2.0, 3.0));
            clicks.extend(fx.sounds.drain().into_iter().filter_map(|c| match c {
                SoundCommand::Start(s) => Some(s),
                _ => None,
            }));
        }
        clicks
    }

    #[test]
    fn the_geiger_counter_throws_the_dice_twice_in_every_frame() {
        for silent in [0, 201, 250, 255] {
            assert_eq!(geiger_clicks(silent, 2000).len(), 0, "range byte {silent}");
        }
        // Chance of one of two throws: 1 - (1 - p)^2 at 95, 28 and 2 of 128.
        for (range, share) in [(10, 0.934), (60, 0.390), (180, 0.031)] {
            let n = geiger_clicks(range, 20_000).len() as f32 / 20_000.0;
            assert!((n - share).abs() < 0.015, "range byte {range}: {n}");
        }
    }

    #[test]
    fn geiger_clicks_are_the_first_three_and_never_louder_than_three_quarters() {
        for (range, third) in [
            (10, false),
            (15, false),
            (60, true),
            (110, true),
            (140, false),
        ] {
            let clicks = geiger_clicks(range, 5000);
            let has = |n: &str| clicks.iter().any(|s| s.name.as_deref() == Some(n));
            assert!(has("player/geiger1.wav") && has("player/geiger2.wav"));
            assert_eq!(has("player/geiger3.wav"), third, "range byte {range}");
            assert!(clicks.iter().all(|s| (0.25..=0.7481).contains(&s.volume)
                && s.entity == 3
                && s.channel == chan::ITEM
                && s.attenuation == 1.0));
        }
    }

    #[test]
    fn the_reducer_keeps_the_values_the_server_sent() {
        let mut h = HudState::default();
        h.handle(
            &SvcMessage::NewUserMsg(UserMsgDesc {
                id: 70,
                size: 1,
                name: "Health".into(),
            }),
            0.0,
        );
        h.handle(&um("Health", CsUserMsg::Health(87)), 1.0);
        h.handle(&um("Battery", CsUserMsg::Battery(55)), 1.0);
        h.handle(
            &um(
                "Money",
                CsUserMsg::Money {
                    amount: 800,
                    flash: true,
                },
            ),
            1.0,
        );
        h.handle(
            &um(
                "CurWeapon",
                CsUserMsg::CurWeapon {
                    is_active: true,
                    weapon_id: 7,
                    clip_ammo: 30,
                },
            ),
            1.0,
        );
        h.handle(
            &um(
                "AmmoX",
                CsUserMsg::AmmoX {
                    ammo_id: 2,
                    amount: 90,
                },
            ),
            1.0,
        );
        h.handle(&um("RoundTime", CsUserMsg::RoundTime(115)), 10.0);
        assert_eq!(h.user_messages[&70].name, "Health");
        assert_eq!((h.health, h.armor, h.money), (87, 55, 800));
        assert!(h.money_flash);
        assert_eq!((h.money_change, h.money_change_seq), (800, 1));
        // The same money again changes nothing, and a new life starts with none.
        h.set_money(800, true);
        assert_eq!((h.money_change, h.money_change_seq), (0, 1));
        assert!(!h.money_flash);
        h.armor_type = 1;
        h.handle(&um("Battery", CsUserMsg::Battery(20)), 1.0);
        assert_eq!((h.armor, h.armor_type), (20, 1));
        h.handle(&um("Battery", CsUserMsg::Battery(0)), 1.0);
        assert_eq!((h.armor, h.armor_type), (0, 0));
        (h.armor, h.armor_type) = (55, 1);
        assert_eq!(
            h.current_weapon,
            Some(CurrentWeapon {
                is_active: true,
                weapon_id: 7,
                clip: 30
            })
        );
        assert_eq!(h.clips[&7], 30);
        assert_eq!(h.ammo[&2], 90);
        assert_eq!(h.round_seconds_left(25.0), 100.0);
        assert_eq!(h.round_seconds_left(1000.0), 0.0);
    }

    /// client.dll `0x1004dd80`: the first picture after `RoundTime` sets the end of the round, and
    /// the bar of a spectator (`0x10035090`) still has the clock of the picture before.
    #[test]
    fn the_round_ends_from_the_first_picture_and_the_bar_is_one_behind() {
        let mut h = HudState::default();
        h.handle(&um("RoundTime", CsUserMsg::RoundTime(90)), 100.0);
        h.draw_at(50.0);
        assert_eq!(h.round_seconds_left(0.0), 90.0);
        assert_eq!(h.round_seconds_label(0.0), Some(0));
        h.draw_at(50.5);
        assert_eq!(h.round_seconds_left(0.0), 89.5);
        assert_eq!(h.round_seconds_label(0.0), Some(90));
        h.draw_at(51.5);
        assert_eq!(h.round_seconds_label(0.0), Some(89));
        // A bomb on the ground leaves the time, a planted one hides it (`0x10050f90`), also after
        // the explosion.
        let mut say = |name: &str, msg| {
            h.handle(&um(name, msg), 100.0);
            h.round_seconds_label(0.0)
        };
        let drop = |planted| CsUserMsg::BombDrop {
            origin: Vec3::ZERO,
            planted,
        };
        assert_eq!(say("BombDrop", drop(false)), Some(89));
        assert_eq!(say("BombDrop", drop(true)), None);
        assert_eq!(say("BombPickup", CsUserMsg::BombPickup), None);
        assert_eq!(say("ShowTimer", CsUserMsg::ShowTimer), Some(89));
        h.handle(&um("RoundTime", CsUserMsg::RoundTime(20)), 100.0);
        assert_eq!(h.round_seconds_left(0.0), 88.5);
        h.draw_at(52.0);
        assert_eq!(h.round_seconds_left(0.0), 20.0);
        h.draw_at(80.0);
        assert_eq!(h.round_seconds_left(0.0), 0.0);
    }

    #[test]
    fn scores_teams_and_status_icons() {
        let mut h = HudState::default();
        h.handle(
            &um(
                "ScoreInfo",
                CsUserMsg::ScoreInfo {
                    player_id: 3,
                    frags: 5,
                    deaths: 2,
                    class_id: 1,
                    team_id: 2,
                },
            ),
            0.0,
        );
        h.handle(
            &um(
                "TeamInfo",
                CsUserMsg::TeamInfo {
                    player_id: 3,
                    team_name: "CT".into(),
                },
            ),
            0.0,
        );
        h.handle(
            &um(
                "ScoreAttrib",
                CsUserMsg::ScoreAttrib {
                    player_id: 3,
                    flags: 1,
                },
            ),
            0.0,
        );
        h.handle(
            &um(
                "StatusIcon",
                CsUserMsg::StatusIcon {
                    status: 1,
                    sprite_name: "buyzone".into(),
                    color: Some([0, 160, 0]),
                },
            ),
            0.0,
        );
        h.handle(
            &um(
                "StatusIcon",
                CsUserMsg::StatusIcon {
                    status: 1,
                    sprite_name: "defuser".into(),
                    color: None,
                },
            ),
            0.0,
        );
        h.handle(
            &um(
                "StatusIcon",
                CsUserMsg::StatusIcon {
                    status: 0,
                    sprite_name: "buyzone".into(),
                    color: None,
                },
            ),
            0.0,
        );
        let p = &h.players[&3];
        assert_eq!((p.frags, p.deaths, p.team_id, p.attrib), (5, 2, 2, 1));
        assert_eq!(p.team, "CT");
        let icons = |h: &HudState| {
            let names = h.status_icons.iter().map(|(name, _)| name.to_string());
            names.collect::<Vec<_>>()
        };
        assert_eq!(icons(&h), ["defuser"]);
        // The bomb takes the free place before it; with every place taken the first one goes.
        for (name, want) in [
            ("c4", "c4 defuser"),
            ("DEFUSER", "c4 DEFUSER"),
            ("rescue", "c4 DEFUSER rescue"),
            ("escape", "c4 DEFUSER rescue escape"),
            ("vipsafety", "vipsafety DEFUSER rescue escape"),
        ] {
            let icon = CsUserMsg::StatusIcon {
                status: 1,
                sprite_name: name.into(),
                color: None,
            };
            h.handle(&um("StatusIcon", icon), 0.0);
            assert_eq!(icons(&h).join(" "), want);
        }
    }

    /// `show_motd` of a plugin sends the name of its page, the page and the name of the server. The
    /// window has the name that counts when it opens.
    #[test]
    fn the_message_window_takes_its_title_when_it_opens() {
        let name = |name: &str| um("ServerName", CsUserMsg::ServerName(name.into()));
        let page = |h: &mut HudState| {
            h.handle(&name("Top players"), 0.0);
            for finished in [false, true] {
                let text = "part ".into();
                h.handle(&um("MOTD", CsUserMsg::Motd { finished, text }), 0.0);
            }
            h.handle(&name("The server"), 0.0);
        };
        let mut h = HudState::default();
        h.handle(&name("The server"), 0.0);
        page(&mut h);
        assert_eq!(h.motd_title, "Top players");
        h.close_vgui_menus();
        // Behind another window it opens later, when the server has its own name again.
        let menu = CsUserMsg::VguiMenu {
            menu_id: 2,
            keys_bitmask: 0x3ff,
            time: -1,
            multipart: false,
            name: String::new(),
        };
        h.handle(&um("VGUIMenu", menu), 0.0);
        page(&mut h);
        assert_eq!(h.vgui_menu.as_ref().map(|menu| menu.menu_id), Some(2));
        h.close_vgui_menu();
        assert_eq!(h.vgui_menu, Some(VguiMenuState::window(VGUI_MENU_MOTD)));
        assert_eq!(h.motd_title, "The server");
    }

    /// Only the player closes the help for spectators; the end of a map takes it away.
    #[test]
    fn a_closed_help_for_spectators_is_told_once() {
        let mut h = HudState::default();
        let mut closed = |close: fn(&mut HudState), number: u8| {
            h.show_vgui_menu(VguiMenuState::window(number));
            close(&mut h);
            std::mem::take(&mut h.spec_help_closed)
        };
        assert!(closed(HudState::close_vgui_menu, VGUI_MENU_SPEC_HELP));
        assert!(!closed(HudState::close_vgui_menu, VGUI_MENU_MOTD));
        assert!(!closed(HudState::close_vgui_menus, VGUI_MENU_SPEC_HELP));
    }

    /// The limit counts the bytes of the message, also those that are no UTF-8.
    #[test]
    fn the_message_of_the_day_is_cut_by_its_bytes() {
        let mut h = HudState::default();
        for (text, finished) in [("\u{f7ff}".repeat(1000), false), ("é".repeat(600), true)] {
            h.handle(&um("MOTD", CsUserMsg::Motd { finished, text }), 0.0);
        }
        assert_eq!(h.motd.chars().filter(|c| *c == '\u{f7ff}').count(), 1000);
        assert_eq!(
            h.motd.chars().filter(|c| *c == 'é').count(),
            (MAX_MOTD_BYTES - 1000) / 2
        );
    }

    #[test]
    fn logs_menus_bars_and_the_motd() {
        let mut h = HudState::default();
        h.handle(
            &um(
                "DeathMsg",
                CsUserMsg::DeathMsg {
                    killer_id: 1,
                    victim_id: 2,
                    headshot: true,
                    weapon: "ak47".into(),
                },
            ),
            0.0,
        );
        h.handle(
            &um(
                "TextMsg",
                CsUserMsg::TextMsg {
                    dest: 4,
                    message: "#Game_scoring".into(),
                    params: vec![],
                },
            ),
            0.0,
        );
        h.handle(
            &um(
                "SayText",
                CsUserMsg::SayText {
                    sender_id: 2,
                    text: "hi".into(),
                    params: vec!["x".into()],
                },
            ),
            0.0,
        );
        h.handle(&um("BarTime", CsUserMsg::BarTime(5)), 7.0);
        h.handle(
            &um(
                "ShowMenu",
                CsUserMsg::ShowMenu {
                    keys_bitmask: 0x3ff,
                    display_time: -1,
                    multipart: true,
                    text: "Choose ".into(),
                },
            ),
            0.0,
        );
        h.handle(
            &um(
                "ShowMenu",
                CsUserMsg::ShowMenu {
                    keys_bitmask: 0x3ff,
                    display_time: -1,
                    multipart: false,
                    text: "a team".into(),
                },
            ),
            0.0,
        );
        for (finished, text) in [(false, "Welcome "), (true, "to the server")] {
            h.handle(
                &um(
                    "MOTD",
                    CsUserMsg::Motd {
                        finished,
                        text: text.into(),
                    },
                ),
                0.0,
            );
        }
        assert!(h.deaths[0].headshot);
        assert_eq!(h.died, BTreeMap::from([(2, 0.0)]));
        assert_eq!(h.text[0].dest, 4);
        assert_eq!(h.chat[0].params, vec!["x".to_string()]);
        assert_eq!(h.bar.unwrap().duration, 5);
        assert_eq!(h.menu.as_ref().unwrap().text, "Choose a team");
        assert!(!h.menu.as_ref().unwrap().multipart);
        assert_eq!(h.motd, "Welcome to the server");
        assert!(h.motd_complete);
        assert_eq!(h.vgui_menu, Some(VguiMenuState::window(VGUI_MENU_MOTD)));
        h.close_vgui_menus();
        h.handle(&um("BarTime", CsUserMsg::BarTime(0)), 9.0);
        assert!(h.bar.is_none());
        // Only the graphical buy menu closes, a text menu waits for the server's `slot10`.
        for (menu_id, stays) in [(28, false), (2, true)] {
            let menu = CsUserMsg::VguiMenu {
                menu_id,
                keys_bitmask: 0x3ff,
                time: -1,
                multipart: false,
                name: String::new(),
            };
            h.handle(&um("VGUIMenu", menu), 9.0);
            h.handle(&um("BuyClose", CsUserMsg::BuyClose), 9.0);
            assert_eq!(h.vgui_menu.is_some(), stays);
            h.close_vgui_menus();
            assert!(h.menu.is_some());
        }
        // A second MOTD starts over.
        h.handle(
            &um(
                "MOTD",
                CsUserMsg::Motd {
                    finished: true,
                    text: "new".into(),
                },
            ),
            0.0,
        );
        assert_eq!(h.motd, "new");
    }

    #[test]
    fn gap_158_intermission_message_sets_hud_flag_until_next_serverinfo() {
        let mut h = HudState::default();
        assert!(!h.intermission);
        h.handle(&SvcMessage::Intermission, 1.0);
        assert!(h.intermission);
    }

    #[test]
    fn reset_hud_clears_what_a_life_drew() {
        let mut h = HudState::default();
        h.handle(&um("Health", CsUserMsg::Health(100)), 0.0);
        h.money = 800;
        h.handle(&um("BarTime", CsUserMsg::BarTime(3)), 0.0);
        h.handle(
            &um(
                "Radar",
                CsUserMsg::Radar {
                    player_id: 1,
                    origin: Vec3::X,
                },
            ),
            0.0,
        );
        h.handle(&SvcMessage::CenterPrint("hello".into()), 0.0);
        let hint = CsUserMsg::HudTextPro {
            text: "#Spec_Duck".into(),
            style: 1,
        };
        h.handle(&um("HudTextPro", hint), 0.0);
        assert_eq!(h.hud_texts.len(), 1);
        h.handle(&um("ResetHUD", CsUserMsg::ResetHud), 0.0);
        assert!(h.hud_texts.is_empty());
        // The centre print is the engine's.
        assert!(h.bar.is_none() && h.center_print.is_some());
        assert_eq!((h.health, h.money), (100, 0));
        assert_eq!(h.hud_resets, 1);
        assert_eq!(h.spectator_updates, 1);
        h.handle(&um("HideWeapon", CsUserMsg::HideWeapon(0x7f)), 0.0);
        h.handle(&um("ResetHUD", CsUserMsg::ResetHud), 0.0);
        assert_eq!(h.hidden, 0x40);
    }

    /// A menu, a flash and a shake of the last life go on in the next one: client.dll's
    /// `ResetHUD` handler (0x10053770) leaves them alone. Only a menu whose parts are still
    /// coming and the scenario icon go.
    #[test]
    fn reset_hud_leaves_menus_and_the_engines_effects() {
        let menu = |multipart, text: &str| CsUserMsg::ShowMenu {
            keys_bitmask: 0x3ff,
            display_time: -1,
            multipart,
            text: text.into(),
        };
        let mut h = HudState::default();
        h.handle(&um("ShowMenu", menu(false, "1. AK-47")), 0.0);
        let team = CsUserMsg::VguiMenu {
            menu_id: 2,
            keys_bitmask: 0x3ff,
            time: -1,
            multipart: false,
            name: String::new(),
        };
        h.handle(&um("VGUIMenu", team), 0.0);
        let flash = CsUserMsg::ScreenFade {
            duration: 4096,
            hold_time: 4096,
            flags: 0,
            color: [255; 4],
        };
        h.handle(&um("ScreenFade", flash), 0.0);
        let shake = CsUserMsg::ScreenShake {
            amplitude: 4096,
            duration: 4096,
            frequency: 256,
        };
        h.handle(&um("ScreenShake", shake), 0.0);
        let icon = CsUserMsg::Scenario {
            active: true,
            sprite: "hostage1".into(),
            alpha: 100,
            flash: None,
        };
        h.handle(&um("Scenario", icon), 0.0);
        h.handle(&um("ResetHUD", CsUserMsg::ResetHud), 0.5);
        assert_eq!(h.menu.as_ref().unwrap().text, "1. AK-47");
        assert!(h.vgui_menu.is_some() && h.screen_fade.is_some());
        assert!(h.screen_shake.is_active());
        assert!(h.scenario.is_none());

        h.handle(&um("ShowMenu", menu(true, "1. Lost ")), 0.6);
        h.handle(&um("ResetHUD", CsUserMsg::ResetHud), 0.7);
        h.handle(&um("ShowMenu", menu(false, "2. Whole")), 0.8);
        assert_eq!(h.menu.as_ref().unwrap().text, "2. Whole");
    }

    #[test]
    fn init_hud_empties_the_chat_and_the_kill_feed() {
        let mut h = HudState::default();
        let say = CsUserMsg::SayText {
            sender_id: 1,
            text: "welcome".into(),
            params: Vec::new(),
        };
        h.handle(&um("SayText", say), 0.0);
        for dest in [2, 3, 4] {
            let line = CsUserMsg::TextMsg {
                dest,
                message: "hello".into(),
                params: Vec::new(),
            };
            h.handle(&um("TextMsg", line), 0.0);
        }
        let death = CsUserMsg::DeathMsg {
            killer_id: 1,
            victim_id: 2,
            headshot: false,
            weapon: "ak47".into(),
        };
        h.handle(&um("DeathMsg", death), 0.0);
        h.handle(&um("InitHUD", CsUserMsg::InitHud), 0.0);
        assert!(h.chat.is_empty() && h.deaths.is_empty());
        let left: Vec<u8> = h.text.iter().map(|line| line.dest).collect();
        assert_eq!(left, [2, 4]);
    }

    #[test]
    fn the_windows_of_the_server_open_one_after_the_other() {
        let mut h = HudState::default();
        let open = |h: &HudState| h.vgui_menu.as_ref().map(|menu| menu.menu_id);
        let ask = |h: &mut HudState, menu_id: u8| {
            let menu = CsUserMsg::VguiMenu {
                menu_id,
                keys_bitmask: 0x3ff,
                time: -1,
                multipart: false,
                name: String::new(),
            };
            h.handle(&um("VGUIMenu", menu), 0.0);
        };
        // One that is open or waits already keeps its place.
        for menu_id in [2, 28, 2, 9, 28] {
            ask(&mut h, menu_id);
            assert_eq!(open(&h), Some(2));
        }
        for left in [Some(28), Some(9), None, None] {
            h.close_vgui_menu();
            assert_eq!(open(&h), left);
        }
        // The HUD of the next map and the end of a map close them all.
        ask(&mut h, 2);
        ask(&mut h, 9);
        h.handle(&um("InitHUD", CsUserMsg::InitHud), 0.0);
        assert_eq!((open(&h), h.vgui_waiting.len()), (None, 0));
        ask(&mut h, 2);
        ask(&mut h, 9);
        h.handle(&SvcMessage::Intermission, 0.0);
        assert_eq!((open(&h), h.vgui_waiting.len()), (None, 0));
        // Then only the message of the day comes up, and it stays when the scoreboard goes on.
        ask(&mut h, 2);
        ask(&mut h, VGUI_MENU_MOTD);
        h.handle(&SvcMessage::Intermission, 0.0);
        assert_eq!(open(&h), Some(VGUI_MENU_MOTD));
    }

    #[test]
    fn health_armor_and_the_flashlight_start_like_client_dll() {
        let mut h = HudState::default();
        // Full health that is not shown before the server tells it, and an empty flashlight.
        assert_eq!((h.health, h.health_told), (100, false));
        assert_eq!((h.armor, h.armor_told), (0, false));
        assert_eq!((h.flash_battery, h.flashlight_on), (0, false));
        h.handle(&um("Health", CsUserMsg::Health(100)), 0.0);
        assert!(h.health_told && !h.armor_told);
        h.handle(&um("Battery", CsUserMsg::Battery(0)), 0.0);
        assert!(h.armor_told);
        // `ResetHUD` shows the light off and keeps its charge.
        let on = CsUserMsg::Flashlight {
            on: true,
            battery: 73,
        };
        h.handle(&um("Flashlight", on), 0.0);
        assert_eq!((h.flash_battery, h.flashlight_on), (73, true));
        h.handle(&um("ResetHUD", CsUserMsg::ResetHud), 1.0);
        assert_eq!((h.flash_battery, h.flashlight_on), (73, false));
        assert!(h.health_told && h.armor_told);
    }

    /// client.dll 0x10065a30: the bars of a spectator are filled when the line is made anew, which
    /// a value does too, but not before the first text.
    #[test]
    fn a_new_status_bar_fills_the_spectator_bars() {
        let mut h = HudState::default();
        let value = |index| um("StatusValue", CsUserMsg::StatusValue { index, value: 3 });
        let text = |line| {
            let text = "1 %p2".to_string();
            um("StatusText", CsUserMsg::StatusText { line, text })
        };
        let mut seen = Vec::new();
        for msg in [value(1), text(1), text(0), value(2), value(9)] {
            let before = h.spectator_updates;
            h.handle(&msg, 0.0);
            h.drawn(0.1);
            seen.push(h.spectator_updates != before);
        }
        assert_eq!(seen, [false, false, true, true, false]);
        h.handle(&um("ResetHUD", CsUserMsg::ResetHud), 1.0);
        let before = h.spectator_updates;
        h.handle(&value(1), 1.0);
        assert_eq!(h.spectator_updates, before);
    }

    /// client.dll 0x100461f0, 0x10046410, 0x100462a0.
    #[test]
    fn the_crosshair_of_the_free_look_stays_while_the_weapons_are_hidden() {
        let mut h = HudState::default();
        let mut after = |bits| {
            h.handle(&um("Crosshair", CsUserMsg::Crosshair(1)), 0.0);
            h.handle(&um("HideWeapon", CsUserMsg::HideWeapon(bits)), 0.0);
            h.crosshair
        };
        assert_eq!([9, 1, 4].map(&mut after), [1, 1, 1]);
        assert_eq!([0, 8, 0x40, 0x41].map(after), [0, 0, 0, 0]);
        let mut after = |message| {
            h.handle(&um("Crosshair", CsUserMsg::Crosshair(1)), 0.0);
            h.handle(&um("", message), 0.0);
            h.crosshair
        };
        assert_eq!(after(CsUserMsg::Crosshair(0)), 0);
        let mut weapon = |is_active, weapon_id| {
            after(CsUserMsg::CurWeapon {
                is_active,
                weapon_id,
                clip_ammo: -1,
            })
        };
        // The dead hold none.
        assert_eq!((weapon(false, 0xFF), weapon(true, 29)), (1, 0));
    }

    /// client.dll 0x10065c00: `%p` and `%i` also write into the table of the players.
    #[test]
    fn whoever_is_named_in_the_crosshair_is_the_player_looked_at_last() {
        let mut h = HudState::default();
        let value = |index, value| um("StatusValue", CsUserMsg::StatusValue { index, value });
        let text = |line, text: &str| {
            let text = text.to_string();
            um("StatusText", CsUserMsg::StatusText { line, text })
        };
        h.handle(&text(0, "1 %c1: %p2\n2  %h: %i3%%"), 0.0);
        h.handle(&text(1, "1 another line does not exist"), 0.0);
        for (index, number) in [(1, 1), (2, 7), (3, 64), (0, 0), (8, 9)] {
            h.handle(&value(index, number), 0.0);
        }
        assert_eq!(h.last_player, 0, "not before the next picture");
        h.drawn(1.0);
        assert_eq!((h.last_player, h.seen_health.get(&7)), (7, Some(&64)));

        h.handle(&text(0, "1 %c1  %h: %i3%%"), 1.0);
        h.handle(&value(1, 3), 1.0);
        h.handle(&value(3, 20), 1.0);
        h.drawn(1.1);
        assert_eq!((h.last_player, h.seen_health.get(&7)), (7, Some(&20)));
        assert!(h.player_health.is_empty(), "not for the scores");

        h.handle(&um("ResetHUD", CsUserMsg::ResetHud), 2.0);
        assert!(h.status_bar.parts(h.status_bar.format()).is_empty());
    }

    #[test]
    fn round_timer_shows_until_the_bomb_is_planted() {
        let mut h = HudState::default();
        assert!(h.timer_visible, "a server restart sends no ShowTimer");
        let mut bomb = |planted| {
            let origin = Vec3::ZERO;
            h.handle(
                &um("BombDrop", CsUserMsg::BombDrop { origin, planted }),
                0.0,
            );
            let shown = h.timer_visible;
            h.handle(&um("ShowTimer", CsUserMsg::ShowTimer), 1.0);
            (shown, h.timer_visible)
        };
        assert_eq!(bomb(false), (true, true));
        assert_eq!(bomb(true), (false, true));
    }

    #[test]
    fn unknown_usermsg_is_kept() {
        let mut h = HudState::default();
        h.handle(
            &um(
                "ModThing",
                CsUserMsg::Unknown {
                    name: "ModThing".into(),
                    payload: vec![1, 2, 3],
                },
            ),
            0.0,
        );
        assert_eq!(h.unknown_total, 1);
        assert_eq!(
            h.unknown_messages[0],
            UnknownUserMsg {
                id: 70,
                name: "ModThing".into(),
                payload: vec![1, 2, 3]
            }
        );
        // The log is bounded; the count is not.
        for _ in 0..UNKNOWN_CAPACITY + 5 {
            h.handle(
                &um(
                    "ModThing",
                    CsUserMsg::Unknown {
                        name: "ModThing".into(),
                        payload: vec![],
                    },
                ),
                0.0,
            );
        }
        assert_eq!(h.unknown_messages.len(), UNKNOWN_CAPACITY);
        assert_eq!(h.unknown_total, UNKNOWN_CAPACITY as u64 + 6);
    }

    #[test]
    fn update_fires_events_into_tempents_and_sounds() {
        use crate::events::{FxEnv, fev};
        use crate::tempents::ftent;
        use cs_proto48::event::EventArgs;
        use cs_proto48::messages::ResourceEntry;

        let mut precache = crate::precache::PrecacheTables::default();
        precache.add(&[ResourceEntry {
            res_type: crate::resources::res_type::EVENTSCRIPT,
            filename: "events/ak47.sc".into(),
            index: 1,
            download_size: 0,
            flags: 0,
            md5: None,
            reserved: None,
        }]);
        let entities = BTreeMap::new();
        let env = FxEnv::new(5.0, &precache, &entities, &NoWorld);
        let mut fx = ClientEffects::with_seed(1);
        fx.events.queue(
            fev::SERVER,
            1,
            0.0,
            5.0,
            EventArgs {
                entindex: 4,
                ..Default::default()
            },
            Vec3::ZERO,
        );
        let fired = fx.update(&env, 800.0);
        assert_eq!(fired.len(), 1);
        assert_eq!(fx.tempents.active().len(), 1);
        let shell = &fx.tempents.active()[0];
        assert!(shell.has(ftent::GRAVITY));
        assert_eq!(shell.model, ModelRef::Client("models/rshell.mdl"));
        assert_eq!(fx.sounds.pending().len(), 1);
        // The shell lives two seconds, as `EV_EjectBrass` asks.
        assert_eq!(shell.die, 7.0);
        // The entities were moved before the event fired, so the next frame draws it first.
        assert_eq!(fx.tempents.render_list().count(), 0);
        fx.update(&FxEnv::new(5.01, &precache, &entities, &NoWorld), 800.0);
        assert_eq!(fx.tempents.render_list().count(), 1);
    }

    fn shell(attachment: Option<usize>) -> crate::events::ShellEject {
        crate::events::ShellEject {
            origin: Vec3::new(1.0, 2.0, 3.0),
            velocity: Vec3::ZERO,
            yaw: 90.0,
            spin: 9.0,
            attachment,
            model: "models/rshell.mdl",
            kind: crate::tempents::te_bounce::SHELL,
        }
    }

    #[test]
    fn the_local_shell_leaves_from_the_view_model() {
        let precache = crate::precache::PrecacheTables::default();
        let entities = BTreeMap::new();
        let env = FxEnv::new(5.0, &precache, &entities, &NoWorld);
        let mut fx = ClientEffects::with_seed(1);
        fx.eject(&shell(Some(2)), &env);
        fx.gun_attachments = Some([Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z]);
        fx.eject(&shell(Some(2)), &env);
        fx.eject(&shell(None), &env);
        let at: Vec<Vec3> = fx.tempents.active().iter().map(|t| t.origin).collect();
        // No view model drawn yet, attachment 2, another player's.
        let own = Vec3::new(1.0, 2.0, 3.0);
        assert_eq!(at, [own, Vec3::Y, own]);
        let spins: Vec<Vec3> = fx
            .tempents
            .active()
            .iter()
            .map(|t| t.angular_velocity)
            .collect();
        assert!(
            spins.iter().any(|s| s.abs().max_element() > 512.0),
            "{spins:?}"
        );
        assert!(
            spins
                .iter()
                .all(|s| s.x.abs() <= 512.0 * 9.0 && s.y.abs() <= 256.0 * 9.0)
        );
    }

    #[test]
    fn max_shells_stops_only_the_other_players() {
        let precache = crate::precache::PrecacheTables::default();
        let entities = BTreeMap::new();
        let mut fx = ClientEffects::with_seed(1);
        fx.max_shells = 3;
        let env = FxEnv::new(5.0, &precache, &entities, &NoWorld);
        for _ in 0..5 {
            fx.eject(&shell(None), &env);
        }
        assert_eq!(fx.tempents.active().len(), 3);
        fx.eject(&shell(Some(1)), &env);
        assert_eq!(fx.tempents.active().len(), 4);
        // They count for two seconds.
        fx.eject(
            &shell(None),
            &FxEnv::new(7.0, &precache, &entities, &NoWorld),
        );
        assert_eq!(fx.tempents.active().len(), 4);
        fx.eject(
            &shell(None),
            &FxEnv::new(7.01, &precache, &entities, &NoWorld),
        );
        assert_eq!(fx.tempents.active().len(), 5);
    }

    /// `hw.dll` `0x101b11b0`: the effects of a demo step by `cl.time - cl.oldtime`, which stays the
    /// frame time when the clock is set back by a millisecond between two pictures.
    #[test]
    fn effects_do_not_feel_the_clock_being_set_right() {
        let precache = crate::precache::PrecacheTables::default();
        let entities = BTreeMap::new();
        let frame = |oldtime: Option<f64>| {
            let mut env = FxEnv::new(1.0, &precache, &entities, &NoWorld);
            let mut fx = ClientEffects::with_seed(1);
            fx.update(&env, 800.0);
            let thrown = crate::events::ShellEject {
                velocity: Vec3::new(100.0, 0.0, 0.0),
                ..shell(Some(1))
            };
            fx.eject(&thrown, &env);
            let before = fx.tempents.active()[0].origin;
            (env.time, env.oldtime) = (1.049, oldtime);
            fx.update(&env, 0.0);
            let shell = &fx.tempents.active()[0];
            (shell.origin - before).length() / shell.velocity.length()
        };
        assert!((frame(Some(0.999)) - 0.05).abs() < 1e-5);
        assert!((frame(None) - 0.049).abs() < 1e-5);
    }

    /// `gHUD.m_flTime` is the time of the last picture; what counts down on the screen starts there.
    #[test]
    fn messages_count_from_the_last_picture() {
        let precache = crate::precache::PrecacheTables::default();
        let entities = BTreeMap::new();
        let mut env = FxEnv::new(1.0, &precache, &entities, &NoWorld);
        let mut fx = ClientEffects::with_seed(1);
        fx.update(&env, 800.0);
        env.time = 1.05;
        let death = CsUserMsg::DeathMsg {
            killer_id: 0,
            victim_id: 2,
            headshot: false,
            weapon: "ak47".into(),
        };
        fx.handle(&um("DeathMsg", death), &env);
        fx.handle(&um("RoundTime", CsUserMsg::RoundTime(90)), &env);
        assert_eq!(fx.hud.died[&2], 1.0);
        assert_eq!(fx.hud.round_time_at, 1.05);
        fx.update(&env, 800.0);
        assert_eq!(fx.hud.message_time, 1.0);
        env.time = 1.1;
        fx.update(&env, 800.0);
        assert_eq!(fx.hud.message_time, 1.05);
    }

    #[test]
    fn a_kill_keeps_the_teams_and_names_of_its_time() {
        let mut h = HudState::default();
        let say = |h: &mut HudState, name: &str, msg| h.handle(&um(name, msg), 0.0);
        let info = |player_id, team: &str| CsUserMsg::TeamInfo {
            player_id,
            team_name: team.into(),
        };
        let kill = || CsUserMsg::DeathMsg {
            killer_id: 1,
            victim_id: 2,
            headshot: false,
            weapon: "ak47".into(),
        };
        // `ScoreInfo` does not name the team, a spectator has no colour.
        let score = CsUserMsg::ScoreInfo {
            player_id: 1,
            frags: 0,
            deaths: 0,
            class_id: 0,
            team_id: 2,
        };
        say(&mut h, "ScoreInfo", score);
        say(&mut h, "TeamInfo", info(2, "SPECTATOR"));
        say(&mut h, "DeathMsg", kill());
        say(&mut h, "TeamInfo", info(1, "CT"));
        say(&mut h, "TeamInfo", info(2, "TERRORIST"));
        say(&mut h, "DeathMsg", kill());
        let teams: Vec<_> = h
            .deaths
            .iter()
            .map(|d| (d.killer_team, d.victim_team))
            .collect();
        assert_eq!(teams, [(0, 0), (2, 1)]);
        let names = BTreeMap::from([(0, "a".to_string())]);
        let kill = h.deaths.pop_back().unwrap().named(&names);
        assert_eq!(
            (kill.killer_name, kill.victim_name),
            (Some("a".into()), None)
        );
    }

    #[test]
    fn the_console_names_a_kill_like_the_original() {
        let said = |killer, victim, headshot, weapon: &str| {
            let kill = DeathNotice {
                killer,
                victim,
                headshot,
                weapon: weapon.into(),
                ..DeathNotice::default()
            };
            let names = BTreeMap::from([(0, "a".to_string()), (1, "b".to_string())]);
            kill.named(&names).console_text()
        };
        assert_eq!(said(1, 2, false, "usp"), "a killed b with usp\n");
        assert_eq!(
            said(1, 2, true, "ak47"),
            "*** a killed b with a headshot from ak47 ***\n"
        );
        assert_eq!(said(1, 2, false, "teammate"), "a killed his teammate b\n");
        assert_eq!(said(2, 2, false, "grenade"), "b killed self with grenade\n");
        assert_eq!(said(0, 2, false, "world"), "b died\n");
        assert_eq!(said(1, 255, false, "scientist"), "a killed a scientist\n");
    }

    fn server_info() -> SvcMessage {
        SvcMessage::ServerInfo(Box::new(cs_proto48::messages::ServerInfoMsg {
            protocol: 48,
            spawn_count: 1,
            map_crc: 0,
            client_dll_md5: [0; 16],
            max_clients: 8,
            player_slot: 0,
            is_deathmatch: true,
            game_dir: "cstrike".into(),
            hostname: String::new(),
            map_path: "maps/x.bsp".into(),
            map_cycle: String::new(),
            vac_secure: false,
        }))
    }

    #[test]
    fn a_new_server_resets_the_hud_and_the_effects() {
        let precache = crate::precache::PrecacheTables::default();
        let entities = BTreeMap::new();
        let env = FxEnv::new(1.0, &precache, &entities, &NoWorld);
        let mut fx = ClientEffects::with_seed(1);
        fx.hud.handle(&um("Health", CsUserMsg::Health(50)), 0.0);
        fx.tempents
            .spawn_smoke_clouds(Vec3::ZERO, &NoWorld, &mut FxRandom::new(1), 0.0);
        assert_eq!(fx.cleared, 0);
        fx.handle(&server_info(), &env);
        assert_eq!(fx.cleared, 1);
        assert_eq!((fx.hud.health, fx.hud.health_told), (100, false));
        assert!(fx.tempents.active().is_empty());
    }

    #[test]
    fn a_new_round_clears_the_corpses() {
        let mut precache = crate::precache::PrecacheTables::default();
        precache.add(&[cs_proto48::messages::ResourceEntry {
            res_type: crate::resources::res_type::EVENTSCRIPT,
            filename: "events/decal_reset.sc".into(),
            index: 1,
            download_size: 0,
            flags: 0,
            md5: None,
            reserved: None,
        }]);
        let entities = BTreeMap::new();
        let env = FxEnv::new(1.0, &precache, &entities, &NoWorld);
        let mut fx = ClientEffects::with_seed(1);
        fx.handle(
            &um(
                "ClCorpse",
                CsUserMsg::ClCorpse {
                    model: "leet".into(),
                    origin: [0; 3],
                    angles: Vec3::ZERO,
                    time_diff: 0,
                    sequence: 0,
                    body: 0,
                    team: 1,
                    player_id: 2,
                },
            ),
            &env,
        );
        assert_eq!(fx.tempents.corpses_mut().count(), 1);
        fx.events.queue(
            crate::events::fev::SERVER,
            1,
            0.0,
            1.0,
            Default::default(),
            Vec3::ZERO,
        );
        fx.update(&env, 800.0);
        assert_eq!(fx.tempents.corpses_mut().count(), 0);
    }

    #[test]
    fn the_hud_collections_are_capped() {
        let mut h = HudState::default();
        let long = "x".repeat(MAX_MOTD_BYTES);
        for _ in 0..3 {
            h.handle(
                &um(
                    "MOTD",
                    CsUserMsg::Motd {
                        finished: false,
                        text: long.clone(),
                    },
                ),
                0.0,
            );
        }
        assert_eq!(h.motd.len(), MAX_MOTD_BYTES);
        for i in 0..10 {
            h.handle(
                &um(
                    "StatusIcon",
                    CsUserMsg::StatusIcon {
                        status: 1,
                        sprite_name: format!("icon{i}"),
                        color: None,
                    },
                ),
                0.0,
            );
        }
        assert_eq!(h.status_icons.iter().count(), 4);
        for i in 0..MAX_TEAM_SCORES + 10 {
            h.handle(
                &um(
                    "TeamScore",
                    CsUserMsg::TeamScore {
                        team_name: format!("team{i}"),
                        score: 1,
                    },
                ),
                0.0,
            );
        }
        assert_eq!(h.team_scores.len(), MAX_TEAM_SCORES);
        // A team already known still updates.
        h.handle(
            &um(
                "TeamScore",
                CsUserMsg::TeamScore {
                    team_name: "team0".into(),
                    score: 9,
                },
            ),
            0.0,
        );
        assert_eq!(h.team_scores["team0"], 9);
        let chunk = "m".repeat(MAX_MENU_BYTES / 2 + 1);
        for _ in 0..4 {
            h.handle(
                &um(
                    "ShowMenu",
                    CsUserMsg::ShowMenu {
                        keys_bitmask: 1,
                        display_time: -1,
                        multipart: true,
                        text: chunk.clone(),
                    },
                ),
                0.0,
            );
        }
        assert!(h.menu.as_ref().unwrap().text.len() <= MAX_MENU_BYTES);
    }

    #[test]
    fn centre_text_sets_the_centre_print() {
        let mut h = HudState::default();
        h.handle(
            &um(
                "TextMsg",
                CsUserMsg::TextMsg {
                    dest: 4,
                    message: "Round start".into(),
                    params: vec![],
                },
            ),
            0.0,
        );
        assert_eq!(h.center_print.as_deref(), Some("Round start"));
    }

    #[test]
    fn sounds_and_temp_entities_go_where_they_belong() {
        let precache = crate::precache::PrecacheTables::default();
        let entities = BTreeMap::new();
        let env = FxEnv::new(1.0, &precache, &entities, &NoWorld);
        let mut fx = ClientEffects::with_seed(2);
        fx.handle(&SvcMessage::StopSound((9 << 3) | 2), &env);
        assert_eq!(
            fx.sounds.pending(),
            &[SoundCommand::Stop {
                entity: 9,
                channel: 2
            }]
        );
        let te = cs_proto48::tempent::sparks(Vec3::new(8.0, 8.0, 8.0));
        fx.handle(
            &SvcMessage::TempEntity {
                te_type: te.te_type,
                raw: te.payload,
            },
            &env,
        );
        assert_eq!(fx.tempents.active().len(), 1);
    }

    #[test]
    fn a_fizz_takes_box_yaw_and_current_from_the_entity_it_names() {
        struct Water;
        impl FxWorld for Water {
            fn brush_bounds(&self, model: &ModelRef) -> Option<(Vec3, Vec3)> {
                (*model == ModelRef::Precached(12)).then_some((Vec3::ZERO, Vec3::splat(100.0)))
            }
        }
        let mut precache = crate::precache::PrecacheTables::default();
        precache.models.insert(
            20,
            crate::precache::PrecacheEntry {
                name: "sprites/bubble.spr".into(),
                download_size: 0,
                flags: 0,
            },
        );
        let mut water = cs_proto48::delta::GoldSrcEntityState {
            modelindex: 12,
            rendercolor: [0, 50, 0],
            ..Default::default()
        };
        water.angles.y = 180.0;
        let entities = BTreeMap::from([(77, water)]);
        let env = FxEnv::new(1.0, &precache, &entities, &Water);
        let te = cs_proto48::tempent::fizz(77, 20, 3);
        let mut fx = ClientEffects::with_seed(2);
        fx.handle(
            &SvcMessage::TempEntity {
                te_type: te.te_type,
                raw: te.payload,
            },
            &env,
        );
        assert_eq!(fx.tempents.active().len(), 4);
        for t in fx.tempents.active() {
            assert!((t.velocity.x + 50.0).abs() < 1e-3 && t.velocity.y.abs() < 1e-3);
        }
    }

    #[test]
    fn player_sprites_start_where_the_player_is() {
        let mut precache = crate::precache::PrecacheTables::default();
        precache.models.insert(
            20,
            crate::precache::PrecacheEntry {
                name: "sprites/x.spr".into(),
                download_size: 0,
                flags: 0,
            },
        );
        let player = cs_proto48::delta::GoldSrcEntityState {
            origin: Vec3::new(500.0, 600.0, 700.0),
            ..Default::default()
        };
        let entities = BTreeMap::from([(3, player.clone())]);
        let env = FxEnv::new(1.0, &precache, &entities, &NoWorld);
        let te = cs_proto48::tempent::player_sprites(3, 20, 5, 0);
        let mut fx = ClientEffects::with_seed(2);
        fx.handle(
            &SvcMessage::TempEntity {
                te_type: te.te_type,
                raw: te.payload,
            },
            &env,
        );
        assert_eq!(fx.tempents.active().len(), 5);
        for t in fx.tempents.active() {
            let off = t.origin - player.origin;
            assert!(off.abs().cmple(Vec3::new(10.0, 10.0, 36.0)).all(), "{off}");
        }
    }

    #[test]
    fn local_predicted_footsteps_suppressed_end_to_end_in_client_effects() {
        let mut precache = crate::precache::PrecacheTables::default();
        precache.sounds.insert(
            1,
            crate::precache::PrecacheEntry {
                name: "player/pl_step1.wav".into(),
                download_size: 0,
                flags: 0,
            },
        );
        let entities = BTreeMap::new();
        let step = |entity: u16| {
            SvcMessage::Sound(cs_proto48::messages::SoundMsg {
                flags: 0,
                volume: 128,
                attenuation: 0.8,
                channel: 4,
                entity,
                sound_index: 1,
                origin: Vec3::ZERO,
                pitch: 100,
            })
        };

        let mut env = FxEnv::new(1.0, &precache, &entities, &NoWorld);
        env.local_player = 2;
        env.prediction_active = true;
        let mut fx = ClientEffects::with_seed(3);
        fx.handle(&step(2), &env);
        assert!(fx.sounds.pending().is_empty());
        assert_eq!(fx.sounds.suppressed_local_steps, 1);

        // Remote player's footstep still passes through.
        fx.handle(&step(3), &env);
        assert_eq!(fx.sounds.pending().len(), 1);
        fx.sounds.clear();

        // With prediction disabled (`cl_nopred 1` or demo playback), local footsteps play.
        env.prediction_active = false;
        fx.handle(&step(2), &env);
        assert_eq!(fx.sounds.pending().len(), 1);
    }

    #[test]
    fn inactive_cur_weapon_does_not_clobber_active_weapon() {
        let mut h = HudState::default();
        h.handle(
            &um(
                "CurWeapon",
                CsUserMsg::CurWeapon {
                    is_active: true,
                    weapon_id: 16,
                    clip_ammo: 12,
                },
            ),
            0.0,
        );
        h.handle(
            &um(
                "CurWeapon",
                CsUserMsg::CurWeapon {
                    is_active: false,
                    weapon_id: 29,
                    clip_ammo: -1,
                },
            ),
            0.0,
        );
        assert_eq!(
            h.current_weapon,
            Some(CurrentWeapon {
                is_active: true,
                weapon_id: 16,
                clip: 12,
            })
        );
        assert_eq!(h.clips.get(&29), Some(&-1));

        h.handle(
            &um(
                "CurWeapon",
                CsUserMsg::CurWeapon {
                    is_active: false,
                    weapon_id: 0,
                    clip_ammo: 0,
                },
            ),
            0.0,
        );
        assert_eq!(h.current_weapon.unwrap().weapon_id, 16);
    }

    #[test]
    fn reset_menu_clears_open_menu_while_multipart_prefix_stays_open() {
        let mut h = HudState::default();
        h.handle(
            &um(
                "ShowMenu",
                CsUserMsg::ShowMenu {
                    keys_bitmask: 0b11,
                    display_time: 10,
                    multipart: false,
                    text: "1. CT\n2. T\n".to_string(),
                },
            ),
            0.0,
        );
        assert!(h.menu.is_some());

        h.handle(
            &um(
                "ShowMenu",
                CsUserMsg::ShowMenu {
                    keys_bitmask: 0,
                    display_time: 0,
                    multipart: false,
                    text: String::new(),
                },
            ),
            0.0,
        );
        assert!(h.menu.is_none());

        h.handle(
            &um(
                "ShowMenu",
                CsUserMsg::ShowMenu {
                    keys_bitmask: 0b11,
                    display_time: 10,
                    multipart: true,
                    text: String::new(),
                },
            ),
            0.0,
        );
        assert!(h.menu.as_ref().is_some_and(|m| m.multipart));
    }

    #[test]
    fn phase8_hud_and_effect_messages_update_state() {
        let mut fx = ClientEffects::default();
        let precache = crate::precache::PrecacheTables::default();
        let entities = BTreeMap::new();
        let env = FxEnv::new(1.5, &precache, &entities, &crate::tempents::NoWorld);

        fx.handle(
            &SvcMessage::LightStyle {
                index: 12,
                pattern: "azm".to_string(),
            },
            &env,
        );
        let vals_t0 = evaluate_lightstyles(&fx.hud.lightstyles, 0.0);
        let vals_t1 = evaluate_lightstyles(&fx.hud.lightstyles, 0.1);
        let vals_t2 = evaluate_lightstyles(&fx.hud.lightstyles, 0.2);
        assert_eq!(vals_t0[12], 0.0);
        assert!((vals_t1[12] - 25.0 / 12.0).abs() < 1e-4);
        assert!((vals_t2[12] - 1.0).abs() < 1e-4);
        let styles = std::array::from_fn(|i| if i == 0 { "#OFF" } else { "" }.to_string());
        let odd = evaluate_lightstyles(&styles, 0.0);
        assert!(odd[0] > 255.0);
        assert!((odd[1] - 256.0 / 264.0).abs() < 1e-6);

        fx.handle(
            &SvcMessage::Customization(CustomizationMsg {
                player: 2,
                res_type: crate::resources::res_type::DECAL,
                filename: "!MD5deadbeef".to_string(),
                index: 0,
                download_size: 512,
                flags: 1,
                md5: Some([0xAB; 16]),
            }),
            &env,
        );
        assert_eq!(
            fx.hud.custom_decals.get(&2).map(|c| c.filename.as_str()),
            Some("!MD5deadbeef")
        );

        fx.hud.handle(
            &um(
                "Fog",
                CsUserMsg::Fog {
                    color: [10, 20, 30],
                    density: 0.004,
                },
            ),
            1.5,
        );
        assert_eq!(
            fx.hud.fog,
            Some(FogState {
                color: [10, 20, 30],
                density: 0.004,
            })
        );
        fx.hud.handle(
            &um(
                "Flashlight",
                CsUserMsg::Flashlight {
                    on: true,
                    battery: 85,
                },
            ),
            1.5,
        );
        assert!(fx.hud.flashlight_on);
        assert_eq!(fx.hud.flash_battery, 85);
        fx.hud.handle(&um("FlashBat", CsUserMsg::FlashBat(70)), 1.6);
        assert_eq!(fx.hud.flash_battery, 70);
        fx.hud.handle(&um("ReceiveW", CsUserMsg::ReceiveW(2)), 1.6);
        assert_eq!(fx.hud.weather, 2);
    }

    #[test]
    fn phase10_hud_text_spec_and_damage_history_reduce() {
        let mut h = HudState::default();
        h.handle(
            &um(
                "HudTextArgs",
                CsUserMsg::HudTextArgs {
                    text: "#Cstrike_Tutor_Buy_Time".to_string(),
                    style: 1,
                    args: vec!["45".to_string()],
                },
            ),
            2.0,
        );
        h.handle(
            &um(
                "HudText",
                CsUserMsg::HudText {
                    text: "GAMEOVER".to_string(),
                    style: 0,
                },
            ),
            2.1,
        );
        assert_eq!(h.hud_texts.len(), 2);
        assert_eq!(h.hud_texts[0].args, vec!["45".to_string()]);

        h.handle(&um("AllowSpec", CsUserMsg::AllowSpec(true)), 2.2);
        assert!(h.allow_spec);
        h.handle(
            &um(
                "SpecHealth2",
                CsUserMsg::SpecHealth2 {
                    health: 88,
                    target: 3,
                },
            ),
            2.3,
        );
        assert_eq!(h.spec_health, Some((88, 3)));

        h.handle(
            &um(
                "Damage",
                CsUserMsg::Damage {
                    armor_damage: 5,
                    health_damage: 27,
                    damage_bits: 0x04,
                    origin: Vec3::new(300.0, 100.0, 0.0),
                },
            ),
            2.4,
        );
        assert_eq!(h.damage_history.len(), 1);
        assert_eq!(h.damage_history[0].0.health, 27);
    }

    #[test]
    fn send_audio_makes_the_dot_of_its_sender_blink() {
        let mut h = HudState::default();
        h.handle(
            &um(
                "SendAudio",
                CsUserMsg::SendAudio {
                    sender_id: 3,
                    audio_code: "%!MRAD_GO".to_string(),
                    pitch: 100,
                },
            ),
            10.0,
        );
        // Dark first, then a change every 0.15 s, 22 in all.
        let lit: Vec<bool> = (0..40)
            .map(|i| h.player_blinks[&3].step(10.0 + f64::from(i) * 0.1501, 0.15))
            .collect();
        let expected: Vec<bool> = (0..40).map(|i| i < 21 && i % 2 == 1).collect();
        assert_eq!(lit, expected);

        h.handle(
            &um(
                "SendAudio",
                CsUserMsg::SendAudio {
                    sender_id: 0,
                    audio_code: "%!MRAD_ctwin".to_string(),
                    pitch: 100,
                },
            ),
            11.0,
        );
        assert!(!h.player_blinks.contains_key(&0));

        h.handle(&um("NVGToggle", CsUserMsg::NvgToggle(true)), 11.0);
        assert!(h.night_vision);
        h.handle(&um("ResetHUD", CsUserMsg::ResetHud), 12.0);
        assert!(
            !h.night_vision,
            "CHudNightVision::Reset switches the overlay off (gap_219)"
        );
        assert!(!h.player_blinks.is_empty(), "a new life changes no dot");
        h.handle(&um("InitHUD", CsUserMsg::InitHud), 13.0);
        assert!(h.player_blinks.is_empty());
    }

    #[test]
    fn the_radar_dot_of_a_talking_player_blinks() {
        let mut h = HudState::default();
        let mut lit = |slots: &[u8], now: f64| {
            h.set_talking_players(slots, 8);
            h.player_blinks.get(&3).map(|b| b.step(now, 0.15))
        };
        assert_eq!(lit(&[2], 1.0), Some(false));
        assert_eq!(lit(&[2], 1.1), Some(false));
        assert_eq!(lit(&[2], 1.16), Some(true));
        assert_eq!(lit(&[2], 1.3), Some(true));
        assert_eq!(lit(&[2], 1.32), Some(false));
        assert_eq!(lit(&[], 1.33), None);
        // The original leaves the last slot out (`entindex < maxclients`).
        h.set_talking_players(&[7], 8);
        assert!(h.player_blinks.is_empty());
    }

    #[test]
    fn players_are_dead_until_the_server_says_otherwise() {
        let mut h = HudState::default();
        let info = |player_id| CsUserMsg::TeamInfo {
            player_id,
            team_name: "CT".into(),
        };
        h.handle(&um("TeamInfo", info(2)), 0.0);
        assert_eq!(h.players[&2].attrib, 0);
        h.handle(&um("InitHUD", CsUserMsg::InitHud), 0.0);
        h.handle(&um("TeamInfo", info(3)), 0.0);
        assert_eq!((h.players[&2].attrib, h.players[&3].attrib), (1, 1));
        let alive = CsUserMsg::ScoreAttrib {
            player_id: 3,
            flags: 2 | 4 | 8,
        };
        h.handle(&um("ScoreAttrib", alive), 0.0);
        let death = CsUserMsg::DeathMsg {
            killer_id: 0,
            victim_id: 3,
            headshot: false,
            weapon: "worldspawn".into(),
        };
        h.handle(&um("DeathMsg", death), 0.0);
        assert_eq!(h.players[&3].attrib, 1 | 4, "the bomb and the kit are gone");
    }

    #[test]
    fn health_info_account_req_state_and_force_cam_reduce() {
        let mut h = HudState::default();
        h.handle(
            &um(
                "HealthInfo",
                CsUserMsg::HealthInfo {
                    player_id: 2,
                    health: 73,
                },
            ),
            1.0,
        );
        h.handle(
            &um(
                "Account",
                CsUserMsg::Account {
                    player_id: 2,
                    amount: 4250,
                },
            ),
            1.0,
        );
        h.handle(&um("ReqState", CsUserMsg::ReqState), 1.0);
        h.handle(
            &um(
                "ForceCam",
                CsUserMsg::ForceCam {
                    forcecam: 1,
                    forcechasecam: 0,
                    fadetoblack: 0,
                },
            ),
            1.0,
        );
        assert_eq!(h.player_health.get(&2).copied(), Some(73));
        assert_eq!(h.player_money.get(&2).copied(), Some(4250));
        assert_eq!(h.req_state_count, 1);
        assert_eq!(h.force_cam, Some((1, 0, 0)));
        // `gmsgHLTV`: without the high bit it is a field of view, and 0 is for everyone.
        for (client, flags, health) in [(2, 50 | 0x80, 50), (2, 90, 50), (0, 100 | 0x80, 100)] {
            h.handle(&um("HLTV", CsUserMsg::Hltv { client, flags }), 1.0);
            assert_eq!(h.seen_health[&2], health);
        }
        assert_eq!(h.player_fov, BTreeMap::from([(2, 90)]));
    }

    /// A director's colour is `0x00RRGGBB` whatever the top byte says, for both colours.
    #[test]
    fn director_text_keeps_its_floats() {
        let mut h = HudState::default();
        let mut drc = vec![cs_proto48::messages::drc::CMD_MESSAGE, 2];
        drc.extend(0x7fff_7828_u32.to_le_bytes());
        for f in [-1.0f32, 0.25, 0.01, 0.2, 2.0, 0.07] {
            drc.extend(f.to_le_bytes());
        }
        drc.extend(b"RETAKES BOMBSITE A\0");
        h.handle(&SvcMessage::Director(drc), 1.5);
        let (_, text, since) = h.screen_texts.shown().next().unwrap();
        let want = ScreenText {
            position: [-1.0, 0.25],
            effect: 2,
            color1: [255, 120, 40],
            color2: [255, 120, 40],
            fadein: 0.01,
            fadeout: 0.2,
            holdtime: 2.0,
            fxtime: 0.07,
            text: "RETAKES BOMBSITE A".into(),
        };
        assert_eq!((text, since), (&want, 1.5));
    }
}

#[cfg(test)]
mod gap_155_tests {
    use super::*;
    use crate::tempents::FxRandom;

    #[test]
    fn gap_155_shake_message_uses_4_12_amplitude_duration_and_8_8_frequency() {
        let mut s = ScreenShake::default();
        // amplitude 5.0, duration 2.0 s, frequency 40 Hz (8.8) at t = 10.
        s.message(5 * 4096, 2 * 4096, 40 * 256, 10.0);
        assert_eq!(s.amplitude, 5.0);
        assert_eq!(s.duration, 2.0);
        assert_eq!(s.frequency, 40.0);
        assert_eq!(s.end, 12.0);
        // A later, weaker message restarts the clock but never lowers the amplitude; a zero
        // amplitude does not stop the shake (retail only ever raises it).
        s.message(0, 4096, 256, 11.0);
        assert_eq!(s.amplitude, 5.0);
        assert_eq!(s.end, 12.0);
        assert!(s.is_active());
    }

    #[test]
    fn gap_155_shake_moves_the_view_origin_on_all_axes_and_rolls_then_ends() {
        let mut rng = FxRandom::new(11);
        let mut s = ScreenShake::default();
        s.message(8 * 4096, 4096, 20 * 256, 100.0);
        let mut seen = [false; 3];
        let mut roll_seen = false;
        let mut t = 100.0;
        for _ in 0..60 {
            t += 1.0 / 60.0;
            s.update(t, 1.0 / 60.0, &mut rng);
            for (i, o) in s.applied_offset.iter().enumerate() {
                seen[i] |= o.abs() > 1e-4;
            }
            roll_seen |= s.applied_roll.abs() > 1e-4;
            // |offset| <= amplitude (the draw range) and the roll is a quarter of it.
            assert!(s.applied_offset.iter().all(|o| o.abs() <= 8.0 + 1e-3));
            assert!(s.applied_roll.abs() <= 2.0 + 1e-3);
        }
        assert_eq!(seen, [true; 3], "X, Y and Z all shake");
        assert!(roll_seen);
        // Past the end time everything is cleared and the shake is idle again.
        s.update(102.0, 0.5, &mut rng);
        assert!(!s.is_active());
        assert_eq!(s.applied_offset, [0.0; 3]);
        assert_eq!(s.applied_roll, 0.0);
    }

    #[test]
    fn gap_155_shake_amplitude_decays_each_frame_and_ends_the_shake() {
        let mut rng = FxRandom::new(2);
        let mut s = ScreenShake::default();
        s.message(4096, 4096, 256, 0.0);
        s.update(0.1, 0.1, &mut rng);
        // amplitude -= amplitude * frametime / (frequency * duration) = 1 - 0.1.
        assert!((s.amplitude - 0.9).abs() < 1e-5, "{}", s.amplitude);
        // A frame as long as frequency * duration zeroes the amplitude: the next update ends it.
        s.update(0.2, 1.0, &mut rng);
        assert!(s.amplitude.abs() < 1e-5);
        s.update(0.3, 0.1, &mut rng);
        assert!(!s.is_active());
    }
}

#[cfg(test)]
mod gap_256_tests {
    use super::*;

    #[test]
    fn gap_256_intermission_finale_and_cutscene_set_the_intermission_state() {
        let mut h = HudState::default();
        assert!(!h.intermission && h.intermission_kind == 0);
        h.handle(&SvcMessage::Intermission, 1.0);
        assert!(h.intermission);
        assert_eq!(h.intermission_kind, 1);
        assert!(h.center_print.is_none());

        let mut h = HudState::default();
        h.handle(&SvcMessage::Finale("the end".into()), 2.0);
        assert!(h.intermission);
        assert_eq!(h.intermission_kind, 2);
        assert_eq!(h.center_print.as_deref(), Some("the end"));

        let mut h = HudState::default();
        h.handle(&SvcMessage::Cutscene("meanwhile".into()), 3.0);
        assert!(h.intermission);
        assert_eq!(h.intermission_kind, 3);
        assert_eq!(h.center_print.as_deref(), Some("meanwhile"));
    }

    #[test]
    fn gap_150_shadow_idx_stores_the_sprite_model_index() {
        // client.dll `0x10051cd0` keeps the `ShadowIdx` value in `dword_1012E974`.
        let mut h = HudState::default();
        assert_eq!(h.shadow_index, 0);
        h.user_message(1, &CsUserMsg::ShadowIdx(14), 1.0);
        assert_eq!(h.shadow_index, 14);
    }

    #[test]
    fn gap_256_effects_route_finale_and_cutscene_to_the_hud() {
        use crate::tempents::NoWorld;
        let precache = crate::precache::PrecacheTables::default();
        let entities = std::collections::BTreeMap::new();
        let env = FxEnv::new(1.0, &precache, &entities, &NoWorld);
        let mut fx = ClientEffects::with_seed(1);
        fx.handle(&SvcMessage::Cutscene("x".into()), &env);
        assert!(fx.hud.intermission);
        assert_eq!(fx.hud.intermission_kind, 3);
    }
}
