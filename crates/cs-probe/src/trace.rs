//! A capture turned into what a player could feel, keyed by user command number: per-command
//! state values, and the ordered sounds, events and messages.
//!
//! Command `n` of a script travels in the netchan packet `sync + n`, one command a packet. A
//! server datagram acknowledging sequence `a` therefore shows the state after command
//! `a - sync`. A second client (the observer, on the same team) supplies what the server sends
//! to others about the player: its sounds and events, which a `cl_lw 1` client predicts and is
//! never sent itself.

use std::collections::BTreeMap;

use cs_proto48::CONNECTIONLESS_HEADER;
use cs_proto48::delta::{DeltaRecord, DeltaSchema, DeltaValue};
use cs_proto48::messages::{SvcMessage, SvcParseContext, entity_schema_name, parse_svc_stream};
use cs_proto48::netchan::{FRAGMENT_C2S_SIZE, NetChan, SplitPacketAssembler};
use cs_proto48::usermsg::CsUserMsg;

use crate::capture::{CaptureRecord, Direction};
use crate::dump::split_debug;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Num(f64),
    Text(String),
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Num(v) => write!(f, "{v}"),
            Value::Text(s) => f.write_str(s),
        }
    }
}

pub type Fields = BTreeMap<String, Value>;

/// One sound, event, temp entity or message.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Command number it arrived at.
    pub cmd: i64,
    /// `sound`, `event` or `msg`, with `(others)` when only the observer is sent it.
    pub cat: String,
    /// What it is: sound or event name, message name.
    pub key: String,
    pub params: Fields,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trace {
    /// State after each command that the server answered.
    pub samples: BTreeMap<i64, Fields>,
    pub items: Vec<Item>,
    /// State at the sync point (the last one before command 0).
    pub start: Fields,
    /// Commands the script sent.
    pub commands: i64,
    pub errors: Vec<String>,
}

/// Facts about a run that are not in the capture (the sidecar file next to it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meta {
    pub script: String,
    pub sync: u32,
    pub commands: u32,
    /// Entity number of the scripted player.
    pub slot: u16,
    /// Entity number of the observer, 0 without one.
    pub observer_slot: u16,
}

impl Meta {
    pub fn format(&self) -> String {
        format!(
            "script {}\nsync {}\ncommands {}\nslot {}\nobserver {}\n",
            self.script, self.sync, self.commands, self.slot, self.observer_slot
        )
    }

    pub fn parse(text: &str) -> Result<Meta, String> {
        let map: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.split_once(' ')).collect();
        let get = |k: &str| map.get(k).copied().ok_or(format!("meta: no `{k}`"));
        let num = |k: &str| -> Result<u32, String> {
            get(k)?.parse().map_err(|_| format!("meta: bad `{k}`"))
        };
        Ok(Meta {
            script: get("script")?.to_string(),
            sync: num("sync")?,
            commands: num("commands")?,
            slot: num("slot")? as u16,
            observer_slot: num("observer")? as u16,
        })
    }
}

/// Netchan sequence and acknowledged sequence of a server datagram.
fn header(data: &[u8]) -> Option<(u32, u32)> {
    let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    Some((word(0)? & 0x3FFF_FFFF, word(4)? & 0x3FFF_FFFF))
}

fn field(schema: &DeltaSchema, rec: &DeltaRecord, name: &str) -> f64 {
    schema
        .fields
        .iter()
        .position(|f| f.name == name)
        .and_then(|i| rec.values.get(i))
        .map_or(0.0, |v| match v {
            DeltaValue::Int(v) => f64::from(*v),
            DeltaValue::Uint(v) => f64::from(*v),
            DeltaValue::Float(v) => f64::from(*v),
            DeltaValue::Str(_) => 0.0,
        })
}

/// `clientdata_t` fields by the name a report shows.
const CLIENT_FIELDS: &[(&str, &str)] = &[
    ("punch.pitch", "punchangle[0]"),
    ("punch.yaw", "punchangle[1]"),
    ("punch.roll", "punchangle[2]"),
    ("origin.x", "origin[0]"),
    ("origin.y", "origin[1]"),
    ("origin.z", "origin[2]"),
    ("velocity.x", "velocity[0]"),
    ("velocity.y", "velocity[1]"),
    ("velocity.z", "velocity[2]"),
    ("view_ofs.z", "view_ofs[2]"),
    ("weapon_id", "m_iId"),
    ("next_attack", "m_flNextAttack"),
    ("weaponanim", "weaponanim"),
    ("health", "health"),
    ("maxspeed", "maxspeed"),
    ("fov", "fov"),
    ("flags", "flags"),
    ("waterlevel", "waterlevel"),
    ("deadflag", "deadflag"),
    ("weapons", "weapons"),
    ("in_duck", "bInDuck"),
    ("duck_time", "flDuckTime"),
    ("step_sound_time", "flTimeStepSound"),
    ("fuser1", "fuser1"),
    ("jump_slowdown(fuser2)", "fuser2"),
    ("fuser3", "fuser3"),
    ("iuser1", "iuser1"),
    ("iuser2", "iuser2"),
    ("iuser3", "iuser3"),
    ("ammo_type(vuser4.x)", "vuser4[0]"),
    ("ammo", "vuser4[1]"),
];

/// `weapon_data_t` fields of the held weapon.
const WEAPON_FIELDS: &[(&str, &str)] = &[
    ("clip", "m_iClip"),
    ("weapon_state", "m_iWeaponState"),
    ("next_primary", "m_flNextPrimaryAttack"),
    ("next_secondary", "m_flNextSecondaryAttack"),
    ("time_idle", "m_flTimeWeaponIdle"),
    ("in_reload", "m_fInReload"),
    ("in_special_reload", "m_fInSpecialReload"),
    ("next_reload", "m_flNextReload"),
    ("in_zoom", "m_fInZoom"),
];

/// Messages that say nothing about feel, or repeat on their own clock.
const SKIPPED_USERMSGS: &[&str] = &["Radar", "ReqState", "Location"];

#[derive(Default)]
struct Names {
    sounds: BTreeMap<u16, String>,
    models: BTreeMap<u16, String>,
    events: BTreeMap<u16, String>,
}

impl Names {
    fn of(map: &BTreeMap<u16, String>, index: u16) -> String {
        map.get(&index).cloned().unwrap_or(format!("#{index}"))
    }
}

/// `pl_step3.wav` and `pl_step1.wav` are one sound with a random variant: the trailing digits
/// of the file name become `#` in the key.
pub fn variant_key(name: &str) -> String {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let base = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    if base.len() == stem.len() {
        name.to_string()
    } else {
        format!("{base}#.{ext}")
    }
}

fn params<const N: usize>(list: [(&str, Value); N]) -> Fields {
    list.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// An angle of the wire (0..360) as -180..180, so a change of sign is not a jump of 360.
fn signed_angle(v: f64) -> f64 {
    if v > 180.0 { v - 360.0 } else { v }
}

fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// One decoded server datagram.
struct Frame<'a> {
    time: f64,
    ack: u32,
    messages: Vec<SvcMessage>,
    ctx: &'a SvcParseContext,
}

/// Runs every server datagram of `records` through the live decoder.
fn frames(records: &[CaptureRecord], errors: &mut Vec<String>, mut each: impl FnMut(Frame<'_>)) {
    let mut chan = NetChan::new(FRAGMENT_C2S_SIZE);
    let mut splits = SplitPacketAssembler::default();
    let mut ctx = SvcParseContext::new();
    for (i, record) in records.iter().enumerate() {
        if record.dir != Direction::Received {
            continue;
        }
        let Some(datagram) = splits.push(&record.data) else {
            continue;
        };
        if datagram.len() >= 4 && datagram[..4] == CONNECTIONLESS_HEADER.to_le_bytes() {
            continue;
        }
        let Some((_, ack)) = header(&datagram) else {
            continue;
        };
        let incoming = match chan.process_packet(&datagram) {
            Ok(Some(incoming)) => incoming,
            Ok(None) => continue,
            Err(e) => {
                errors.push(format!("record {i}: netchan: {e}"));
                continue;
            }
        };
        ctx.last_incoming_seq = (incoming.sequence & 0xFF) as u8;
        for stream in std::iter::once(incoming.payload).chain(incoming.completed_normal_stream) {
            match parse_svc_stream(&stream, &mut ctx) {
                Ok(messages) => each(Frame {
                    time: record.time,
                    ack,
                    messages,
                    ctx: &ctx,
                }),
                Err(e) => errors.push(format!("record {i}: svc stream: {e}")),
            }
        }
    }
}

struct Extractor<'m> {
    meta: &'m Meta,
    names: Names,
    /// Entity numbers of the last entity update, in order: what an event's packet index counts.
    packet: Vec<u16>,
    /// Where the player stood at the sync; positions are reported relative to it.
    origin: [f64; 3],
}

impl Extractor<'_> {
    fn who(&self, entity: u16) -> String {
        if entity == self.meta.slot {
            "self".to_string()
        } else if entity == self.meta.observer_slot {
            "observer".to_string()
        } else if entity == 0 {
            "world".to_string()
        } else {
            "entity".to_string()
        }
    }

    /// The sounds, events, temp entities and messages of one message.
    fn items(&self, msg: &SvcMessage, cmd: i64, observer: bool, out: &mut Vec<Item>) {
        let mut push = |cat: &str, key: String, params: Fields| {
            let cat = if observer {
                format!("{cat}(others)")
            } else {
                cat.to_string()
            };
            out.push(Item {
                cmd,
                cat,
                key,
                params,
            });
        };
        // What the observer is told about itself is not about the player.
        let skip = |entity: u16| observer && entity == self.meta.observer_slot;
        match msg {
            SvcMessage::Sound(s) => {
                if skip(s.entity) {
                    return;
                }
                let name = Names::of(&self.names.sounds, s.sound_index);
                push(
                    "sound",
                    format!("{} {}", variant_key(&name), self.who(s.entity)),
                    params([
                        ("file", Value::Text(name)),
                        ("channel", Value::Num(f64::from(s.channel))),
                        ("volume", Value::Num(f64::from(s.volume))),
                        ("attenuation", Value::Num(round(f64::from(s.attenuation)))),
                        ("pitch", Value::Num(f64::from(s.pitch))),
                        ("flags", Value::Num(f64::from(s.flags & !(1 << 3 | 1 << 2)))),
                    ]),
                );
            }
            SvcMessage::Event(events) => {
                for e in events {
                    let args = e.args.unwrap_or_default();
                    // An event about an entity of the update names it by its place in it.
                    let entity = e
                        .packet_index
                        .and_then(|i| self.packet.get(usize::from(i)).copied())
                        .unwrap_or(args.entindex.max(0) as u16);
                    if skip(entity) {
                        continue;
                    }
                    let delay = e.fire_time.map_or(0.0, f64::from);
                    push(
                        "event",
                        Names::of(&self.names.events, e.index),
                        event_params(&args, delay, &self.who(entity)),
                    );
                }
            }
            SvcMessage::EventReliable {
                index,
                args,
                fire_time,
            } => {
                let entity = args.entindex.max(0) as u16;
                if !skip(entity) {
                    push(
                        "event",
                        Names::of(&self.names.events, *index),
                        event_params(args, fire_time.map_or(0.0, f64::from), &self.who(entity)),
                    );
                }
            }
            // The observer is told the same temp entities and world messages; count them once.
            SvcMessage::TempEntity { te_type, raw } if !observer => push(
                "msg",
                format!("tempentity {te_type}"),
                params([("bytes", Value::Num(raw.len() as f64))]),
            ),
            SvcMessage::UserMsg { name, decoded, .. } if !observer => {
                if SKIPPED_USERMSGS.contains(&name.as_str()) {
                    return;
                }
                let mut fields: Fields = match decoded {
                    CsUserMsg::Unknown { payload, .. } => {
                        let hex: String = payload.iter().map(|b| format!("{b:02x}")).collect();
                        params([("payload", Value::Text(hex))])
                    }
                    other => split_debug(&format!("{other:?}"))
                        .1
                        .into_iter()
                        .map(|(k, v)| {
                            let v = v.parse::<f64>().map_or(Value::Text(v.clone()), Value::Num);
                            (k, v)
                        })
                        .collect(),
                };
                // Slots and map positions differ with who joined first and where: name the
                // player by role and leave the position out.
                fields.remove("origin");
                let mut key = name.clone();
                for slot in ["player_id", "sender_id", "killer_id", "victim_id"] {
                    if let Some(Value::Num(id)) = fields.remove(slot) {
                        key = format!("{key} {slot}={}", self.who(id as u16));
                    }
                }
                push("msg", key, fields);
            }
            SvcMessage::WeaponAnim { anim, body } if !observer => push(
                "msg",
                "svc_weaponanim".to_string(),
                params([
                    ("anim", Value::Num(f64::from(*anim))),
                    ("body", Value::Num(f64::from(*body))),
                ]),
            ),
            SvcMessage::StuffText(text) | SvcMessage::CenterPrint(text) if !observer => {
                push("msg", format!("text {}", text.trim()), Fields::new());
            }
            SvcMessage::SetAngle(_)
            | SvcMessage::AddAngle(_)
            | SvcMessage::CrosshairAngle { .. }
                if !observer =>
            {
                let (name, fields) = split_debug(&format!("{msg:?}"));
                push(
                    "msg",
                    name,
                    fields
                        .into_iter()
                        .map(|(k, v)| (k, Value::Text(v)))
                        .collect(),
                );
            }
            _ => {}
        }
    }

    /// Remembers the names and entity numbers later messages refer to.
    fn learn(&mut self, msg: &SvcMessage) {
        if let SvcMessage::PacketEntities(update) = msg {
            self.packet = update.entities.keys().copied().collect();
        }
        if let SvcMessage::ResourceList { resources, .. } = msg {
            for r in resources {
                let map = match r.res_type {
                    0 => &mut self.names.sounds,
                    2 => &mut self.names.models,
                    5 => &mut self.names.events,
                    _ => continue,
                };
                map.insert(r.index, r.filename.clone());
            }
        }
    }

    fn client(&self, ctx: &SvcParseContext, rec: &DeltaRecord, out: &mut Fields) {
        let Some(schema) = ctx.deltas.get("clientdata_t") else {
            return;
        };
        for &(label, name) in CLIENT_FIELDS {
            out.insert(label.to_string(), Value::Num(field(schema, rec, name)));
        }
        let model = field(schema, rec, "viewmodel") as u16;
        out.insert(
            "viewmodel".to_string(),
            Value::Text(Names::of(&self.names.models, model)),
        );
        let held = field(schema, rec, "m_iId") as u8;
        let weapon = ctx
            .weapondata_history
            .get(&ctx.last_incoming_seq)
            .and_then(|w| w.get(&held));
        if let (Some(schema), Some(rec)) = (ctx.deltas.get("weapon_data_t"), weapon) {
            for &(label, name) in WEAPON_FIELDS {
                out.insert(label.to_string(), Value::Num(field(schema, rec, name)));
            }
        }
    }

    /// The player's own entity (what others see), and the grenades and dropped things by model
    /// (`w_flashbang.origin.x`; the first entity of each model).
    fn entities(
        &self,
        ctx: &SvcParseContext,
        entities: &BTreeMap<u16, (u8, DeltaRecord)>,
        out: &mut Fields,
    ) {
        for (&number, (ty, rec)) in entities {
            let Some(schema) = ctx
                .deltas
                .get(entity_schema_name(number, *ty, ctx.max_clients))
            else {
                continue;
            };
            let model = Names::of(&self.names.models, field(schema, rec, "modelindex") as u16);
            if number == self.meta.slot {
                // `blending[0]` tells how far the legs are turned from the view.
                for name in [
                    "sequence",
                    "gaitsequence",
                    "framerate",
                    "blending[0]",
                    "blending[1]",
                ] {
                    out.insert(format!("body.{name}"), Value::Num(field(schema, rec, name)));
                }
                out.insert(
                    "body.pitch".to_string(),
                    Value::Num(signed_angle(field(schema, rec, "angles[0]"))),
                );
                let held = field(schema, rec, "weaponmodel") as u16;
                out.insert(
                    "body.weaponmodel".to_string(),
                    Value::Text(Names::of(&self.names.models, held)),
                );
            } else if number > u16::from(ctx.max_clients)
                && let Some(item) = model
                    .strip_prefix("models/")
                    .and_then(|m| m.strip_suffix(".mdl"))
                    .filter(|m| m.starts_with("w_"))
                && !out.contains_key(&format!("{item}.pitch"))
            {
                out.insert(
                    format!("{item}.pitch"),
                    Value::Num(signed_angle(field(schema, rec, "angles[0]"))),
                );
                for (i, axis) in ["x", "y", "z"].iter().enumerate() {
                    let at = field(schema, rec, &format!("origin[{i}]"));
                    out.insert(
                        format!("{item}.origin.{axis}"),
                        Value::Num(at - self.origin[i]),
                    );
                }
            }
        }
    }
}

fn event_params(args: &cs_proto48::event::EventArgs, delay: f64, who: &str) -> Fields {
    let n = |v: f32| Value::Num(round(f64::from(v)));
    params([
        ("who", Value::Text(who.to_string())),
        ("delay", Value::Num(delay)),
        ("fparam1", n(args.fparam1)),
        ("fparam2", n(args.fparam2)),
        ("iparam1", Value::Num(f64::from(args.iparam1))),
        ("iparam2", Value::Num(f64::from(args.iparam2))),
        ("bparam1", Value::Num(f64::from(args.bparam1))),
        ("bparam2", Value::Num(f64::from(args.bparam2))),
        ("ducking", Value::Num(f64::from(args.ducking))),
        ("pitch_angle", n(args.angles.x)),
        ("yaw_angle", n(args.angles.y)),
    ])
}

/// Two timers still hold what happened before the sync, which depends on how long joining and
/// walking took, not on the script: the weapon's idle countdown until something resets it, and
/// the footstep timer until the player moves. Until then the first reads `untouched` and the
/// second is no sample.
fn drop_carried_over(trace: &mut Trace, start_cmd: i64) {
    let num = |f: &Fields, k: &str| match f.get(k) {
        Some(Value::Num(v)) => Some(*v),
        _ => None,
    };
    let idle = num(&trace.start, "time_idle");
    let (mut counting, mut moved) = (true, false);
    for (&cmd, sample) in &mut trace.samples {
        moved |= ["velocity.x", "velocity.y"]
            .iter()
            .any(|k| num(sample, k).is_some_and(|v| v != 0.0));
        if !moved {
            sample.remove("step_sound_time");
        }
        let expected = idle.map(|v| v - (cmd - start_cmd) as f64 * 0.01);
        counting &= expected
            .zip(num(sample, "time_idle"))
            .is_some_and(|(e, v)| (e - v).abs() < 0.015);
        if counting {
            // Not the value, which the join timing set: only that nothing has reset it yet.
            sample.insert(
                "time_idle".to_string(),
                Value::Text("untouched".to_string()),
            );
        }
    }
}

/// The trace of a run: the player's capture, its sidecar and the observer's capture.
pub fn extract(records: &[CaptureRecord], meta: &Meta, observer: &[CaptureRecord]) -> Trace {
    let mut trace = Trace {
        commands: i64::from(meta.commands),
        ..Trace::default()
    };
    let mut ex = Extractor {
        meta,
        names: Names::default(),
        packet: Vec::new(),
        origin: [0.0; 3],
    };
    let mut money = None;
    let mut armour = None;
    let mut entity_fields = Fields::new();
    let mut latest = Fields::new();
    // Arrival time of each command's answer, to place what the observer hears.
    let mut clock: Vec<(f64, i64)> = Vec::new();
    let end = i64::from(meta.commands);
    let mut errors = Vec::new();
    let mut items = Vec::new();
    let mut start_cmd = -1;
    frames(records, &mut errors, |frame| {
        let cmd = i64::from(frame.ack) - i64::from(meta.sync);
        let inside = cmd >= 0 && cmd < end;
        let mut updated = false;
        for msg in &frame.messages {
            ex.learn(msg);
            match msg {
                SvcMessage::UserMsg { decoded, .. } => match decoded {
                    CsUserMsg::Money { amount, .. } => money = Some(f64::from(*amount)),
                    CsUserMsg::Battery(v) => armour = Some(f64::from(*v)),
                    _ => {}
                },
                SvcMessage::ClientData { record, .. } => {
                    let mut now = Fields::new();
                    ex.client(frame.ctx, record, &mut now);
                    latest = now;
                    updated = true;
                }
                SvcMessage::PacketEntities(update) => {
                    entity_fields.clear();
                    ex.entities(frame.ctx, &update.entities, &mut entity_fields);
                }
                _ => {}
            }
            if inside {
                ex.items(msg, cmd, false, &mut items);
            }
        }
        if !updated || cmd >= end {
            return;
        }
        let mut now = latest.clone();
        now.extend(entity_fields.clone());
        if let Some(v) = money {
            now.insert("money".to_string(), Value::Num(v));
        }
        // No `Battery` message yet means no armour.
        now.insert("armour".to_string(), Value::Num(armour.unwrap_or(0.0)));
        if cmd < 0 {
            start_cmd = cmd;
            for (i, axis) in ["x", "y", "z"].iter().enumerate() {
                if let Some(Value::Num(v)) = now.get(&format!("origin.{axis}")) {
                    ex.origin[i] = *v;
                }
            }
            trace.start = now;
        } else {
            clock.push((frame.time, cmd));
            for (i, axis) in ["x", "y", "z"].iter().enumerate() {
                if let Some(Value::Num(v)) = now.get_mut(&format!("origin.{axis}")) {
                    *v -= ex.origin[i];
                }
            }
            trace.samples.entry(cmd).or_insert(now);
        }
    });
    if !observer.is_empty() && !clock.is_empty() {
        let mut other = Extractor {
            meta,
            names: Names::default(),
            packet: Vec::new(),
            origin: ex.origin,
        };
        frames(observer, &mut errors, |frame| {
            for msg in &frame.messages {
                other.learn(msg);
                // The last answer the player had when this arrived, on the clock both share.
                let at = clock.partition_point(|&(t, _)| t <= frame.time + 0.005);
                if at == 0 {
                    continue;
                }
                let cmd = clock[at - 1].1;
                // After the last command the player's answers stop: nothing to place it by.
                if cmd >= end - 1 && frame.time > clock[clock.len() - 1].0 + 0.1 {
                    continue;
                }
                other.items(msg, cmd, true, &mut items);
            }
        });
    }
    drop_carried_over(&mut trace, start_cmd);
    items.sort_by(|a, b| a.cmd.cmp(&b.cmd).then_with(|| a.cat.cmp(&b.cat)));
    trace.items = items;
    trace.errors = errors;
    trace
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    #[test]
    fn meta_round_trips() {
        let meta = Meta {
            script: "ak47".to_string(),
            sync: 700,
            commands: 100,
            slot: 2,
            observer_slot: 1,
        };
        assert_eq!(Meta::parse(&meta.format()), Ok(meta));
        assert!(Meta::parse("script a").is_err());
    }

    #[test]
    fn variants_of_a_sound_share_a_key() {
        assert_eq!(variant_key("player/pl_step3.wav"), "player/pl_step#.wav");
        assert_eq!(variant_key("weapons/zoom.wav"), "weapons/zoom.wav");
    }

    #[test]
    fn timers_carried_over_from_before_the_sync_are_not_samples() {
        let sample = |idle: f64, speed: f64| -> Fields {
            [
                ("time_idle".to_string(), Value::Num(idle)),
                ("step_sound_time".to_string(), Value::Num(60.0)),
                ("velocity.x".to_string(), Value::Num(speed)),
            ]
            .into()
        };
        let mut t = Trace {
            start: sample(5.0, 0.0),
            samples: [
                (0, sample(4.99, 0.0)),
                (2, sample(4.97, 250.0)),
                (3, sample(1.5, 0.0)),
                (4, sample(1.49, 0.0)),
            ]
            .into(),
            ..Trace::default()
        };
        drop_carried_over(&mut t, -1);
        let has = |c: i64, k: &str| t.samples[&c].contains_key(k);
        let untouched = Value::Text("untouched".to_string());
        assert_eq!(t.samples[&0]["time_idle"], untouched);
        assert_eq!(t.samples[&2]["time_idle"], untouched);
        assert_eq!(t.samples[&3]["time_idle"], Value::Num(1.5));
        assert_eq!(t.samples[&4]["time_idle"], Value::Num(1.49));
        assert!(
            !has(0, "step_sound_time") && has(2, "step_sound_time") && has(4, "step_sound_time")
        );
    }

    #[test]
    fn messages_name_players_by_role_and_leave_positions_out() {
        let meta = Meta {
            slot: 3,
            observer_slot: 2,
            ..Meta::default()
        };
        let ex = Extractor {
            meta: &meta,
            names: Names::default(),
            packet: Vec::new(),
            origin: [0.0; 3],
        };
        let msg = SvcMessage::UserMsg {
            id: 0,
            name: "ScoreAttrib".to_string(),
            decoded: CsUserMsg::ScoreAttrib {
                player_id: 3,
                flags: 1,
            },
        };
        let mut out = Vec::new();
        ex.items(&msg, 4, false, &mut out);
        assert_eq!(out[0].key, "ScoreAttrib player_id=self");
        assert_eq!(out[0].params.keys().collect::<Vec<_>>(), ["flags"]);
    }

    #[test]
    fn an_empty_capture_gives_an_empty_trace() {
        let t = extract(&[], &Meta::default(), &[]);
        assert!(t.samples.is_empty() && t.items.is_empty());
    }

    #[test]
    fn messages_are_placed_on_the_acknowledged_command() {
        let records = SyntheticCapture::new()
            .register(0.4)
            .server(0.5, |w, reg| {
                write_usermsg(
                    w,
                    reg,
                    &CsUserMsg::Money {
                        amount: 800,
                        flash: false,
                    },
                );
            })
            .build();
        // The synthetic server acknowledges nothing (0), so sync 0 puts it on command 0.
        let meta = Meta {
            commands: 10,
            slot: 1,
            ..Meta::default()
        };
        let t = extract(&records, &meta, &[]);
        assert!(t.errors.is_empty(), "{:?}", t.errors);
        assert_eq!(t.items.len(), 1);
        assert_eq!((t.items[0].cmd, t.items[0].key.as_str()), (0, "Money"));
        assert_eq!(t.items[0].params["amount"], Value::Num(800.0));
    }
}
