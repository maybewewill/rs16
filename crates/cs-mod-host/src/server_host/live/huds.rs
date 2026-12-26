//! Texts on the screen with a name. The original client has four channels for them; the server gives
//! these out for each player, so that the texts of several plugins do not overwrite each other.

use cs_mod_api::Permission::Messages;

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("hud_show", Messages, Live, |c| c.hud_show()),
    ("hud_clear", Messages, Live, |c| c.hud_clear()),
];

/// The channels in the order they are given out. The old functions use 1 when a plugin names none.
const CHANNELS: [u8; 4] = [4, 3, 2, 1];
/// One player can have so many texts, seen or waiting.
const MAX_TEXTS: usize = 32;
const MAX_TEXT: usize = 511;
/// The client holds a text for 255 seconds at most; one that is to stay is sent again before.
const LONGEST: f64 = 240.0;
/// The time between two letters is the time to fade in, and each letter glows so long.
const GLOW: f32 = 0.25;
const TYPE: u8 = 2;
const WHITE: [u8; 3] = [255; 3];

#[derive(Clone, Default)]
struct Look {
    x: f32,
    y: f32,
    color: [u8; 3],
    effect: u8,
    fade_in: f32,
    fade_out: f32,
}

struct Text {
    mod_id: String,
    name: String,
    text: String,
    look: Look,
    priority: i64,
    until: f64,
    /// None while it waits for a place.
    channel: Option<u8>,
    /// When it has to be sent, again perhaps.
    send_at: f64,
    /// It was on the screen, so it does not fade in again.
    seen: bool,
}

/// The texts of one player.
#[derive(Default)]
struct Screen {
    texts: Vec<Text>,
    /// Until when a plugin has channels 1 to 4 for a text it sent with a channel of its own.
    others: [f64; 4],
    /// Channels that still show a text that is over.
    old: [bool; 4],
}

#[derive(Default)]
pub(in crate::server_host) struct Huds {
    players: BTreeMap<u8, Screen>,
}

impl Screen {
    /// Gives the channels to the texts with the highest priority. Who has one keeps it as long as
    /// possible. `line`: whether a channel has a line of `plain_hud`.
    fn arrange(&mut self, now: f64, line: impl Fn(u8) -> bool) {
        let Self { texts, others, old } = self;
        let taken = |c: u8| others[usize::from(c) - 1] > now || line(c);
        texts.retain(|t| t.until > now);
        for text in texts.iter_mut() {
            if text.channel.is_some_and(taken) {
                text.leave(now);
            }
        }
        loop {
            // Of equals the one that came first.
            let waiting = (0..texts.len()).filter(|i| texts[*i].channel.is_none());
            let next = waiting.max_by_key(|i| (texts[*i].priority, std::cmp::Reverse(*i)));
            let Some(next) = next else {
                return;
            };
            let used = |c: u8| texts.iter().any(|t| t.channel == Some(c));
            let free = CHANNELS.into_iter().find(|c| !taken(*c) && !used(*c));
            let channel = free.or_else(|| {
                let priority = texts[next].priority;
                let below = |t: &&mut Text| t.channel.is_some() && t.priority < priority;
                let lowest = texts.iter_mut().filter(below).min_by_key(|t| t.priority)?;
                lowest.leave(now)
            });
            let Some(channel) = channel else {
                return;
            };
            texts[next].channel = Some(channel);
            old[usize::from(channel) - 1] = false;
        }
    }

    fn remove(&mut self, gone: impl Fn(&Text) -> bool) {
        for text in self.texts.extract_if(.., |t| gone(t)) {
            if let Some(channel) = text.channel {
                self.old[usize::from(channel) - 1] = true;
            }
        }
    }

    /// The messages that are due.
    fn due(&mut self, slot: u8, now: f64) -> Vec<HudMessageSpec> {
        let mut out = Vec::new();
        for (old, channel) in self.old.iter_mut().zip(1..) {
            if std::mem::take(old) {
                out.push(message(slot, channel, "", &Look::default(), 0.0));
            }
        }
        for text in &mut self.texts {
            let Some(channel) = text.channel.filter(|_| text.send_at <= now) else {
                continue;
            };
            let left = text.until - now;
            text.send_at = if left > LONGEST {
                now + LONGEST - 1.0
            } else {
                f64::INFINITY
            };
            let mut look = text.look.clone();
            // What is on the screen already changes without a blink.
            if std::mem::replace(&mut text.seen, true) && look.effect != TYPE {
                look.fade_in = 0.0;
            }
            out.push(message(
                slot,
                channel,
                &text.text,
                &look,
                left.min(LONGEST) as f32,
            ));
        }
        out
    }
}

impl Text {
    /// Gives its channel back and waits for another.
    fn leave(&mut self, now: f64) -> Option<u8> {
        self.send_at = now;
        self.channel.take()
    }
}

/// `seconds` is the whole time on the screen.
fn message(slot: u8, channel: u8, text: &str, look: &Look, seconds: f32) -> HudMessageSpec {
    let letters = if look.effect == TYPE {
        text.chars().count()
    } else {
        1
    };
    let fades = look.fade_in * letters as f32 + look.fade_out;
    let [r, g, b] = look.color;
    HudMessageSpec {
        slot: Some(slot),
        channel,
        x: look.x,
        y: look.y,
        rgba1: [r, g, b, 255],
        rgba2: [255, 255, 255, 255],
        effect: look.effect,
        fadein: look.fade_in,
        hold: (seconds - fades).max(0.0),
        fadeout: look.fade_out,
        fxtime: GLOW,
        text: text.to_string(),
    }
}

impl Huds {
    /// A plugin has sent a text on a channel of its own choice, to one player or to all.
    pub fn other_text(&mut self, spec: &HudMessageSpec, now: f64, slots: u8) {
        let channel = usize::from(spec.channel.clamp(1, 4)) - 1;
        let until = now + f64::from(spec.fadein + spec.hold + spec.fadeout);
        let slots = spec.slot.map_or(0..slots, |slot| slot..slot + 1);
        for slot in slots {
            self.players.entry(slot).or_default().others[channel] = until;
        }
    }

    pub fn forget_mod(&mut self, mod_id: &str) {
        let screens = self.players.values_mut();
        screens.for_each(|s| s.remove(|t| t.mod_id == mod_id));
    }

    pub fn client_left(&mut self, slot: u8) {
        self.players.remove(&slot);
    }

    pub fn map_end(&mut self) {
        self.players.clear();
    }

    /// The screen of the player is about to be emptied.
    pub fn spawned(&mut self, slot: u8, now: f64) {
        let texts = self.players.get_mut(&slot).map(|s| &mut s.texts);
        texts.into_iter().flatten().for_each(|t| t.send_at = now);
    }
}

/// See [`Huds::other_text`].
pub(in crate::server_host) fn other_text(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    eng: &EngineApi<'_>,
    spec: &HudMessageSpec,
) {
    let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let huds = &mut core.classes.huds;
    huds.other_text(spec, eng.clock(), eng.max_clients());
}

/// Sends the texts that are new, that have moved or that would end too early.
pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let (now, slots) = (eng.clock(), eng.max_clients());
    let mut messages = Vec::new();
    {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let core = &mut *core;
        let huds = &mut core.classes.huds;
        // Of the plugins that run in the game's own hooks.
        if let Some(g) = game.as_deref_mut() {
            let texts = std::mem::take(&mut g.plugin_texts);
            texts.iter().for_each(|t| huds.other_text(t, now, slots));
        }
        for (slot, screen) in &mut huds.players {
            // The client is still to empty its screen after a spawn.
            if game.as_deref().is_some_and(|g| g.hud_reset_pending(*slot)) {
                continue;
            }
            screen.arrange(now, |c| core.screens.has_line(*slot, c));
            messages.append(&mut screen.due(*slot, now));
        }
        let over = |s: &Screen| s.texts.is_empty() && s.others.iter().all(|t| *t <= now);
        huds.players.retain(|_, screen| !over(screen));
    }
    for message in messages {
        send_line(eng, &message);
    }
}

impl Call<'_, '_> {
    /// What each call of a text starts with: `name, x, y, color, priority, effect, fade_in,
    /// fade_out`.
    fn hud(&self) -> Result<(String, Look, i64), LiveError> {
        let name = self.text(0)?;
        if !(1..=64).contains(&name.len()) {
            return Err(self.wrong(0, "a name of 1 to 64 bytes"));
        }
        let place = |at: usize| match self.number_or(at, -1.0)? {
            x if x == -1.0 || (0.0..=1.0).contains(&x) => Ok(x),
            _ => Err(self.wrong(at, "a place from 0 to 1, or -1 for the middle")),
        };
        let fade = |at: usize| match self.number_or(at, 0.0)? {
            x if (0.0..=60.0).contains(&x) => Ok(x),
            _ => Err(self.wrong(at, "a time from 0 to 60 seconds")),
        };
        let effect = match self.arg(5) {
            LiveValue::None => 0,
            LiveValue::Text(name) if name == "flicker" => 1,
            LiveValue::Text(name) if name == "type" => TYPE,
            _ => return Err(self.wrong(5, "\"flicker\" or \"type\"")),
        };
        let look = Look {
            x: place(1)?,
            y: place(2)?,
            color: self.color(3, WHITE)?,
            effect,
            fade_in: fade(6)?,
            fade_out: fade(7)?,
        };
        let priority = match self.arg(4) {
            LiveValue::None => 0,
            _ => self.int(4)?,
        };
        Ok((name, look, priority))
    }

    /// The hud, `player, text, seconds`: without a player it is for all, without a time it stays.
    /// Gives how many have it on their screen; for the others it waits for a place.
    fn hud_show(&mut self) -> Answer {
        let (name, look, priority) = self.hud()?;
        let only = self.player_or_none(8)?;
        let text = match self.arg(9) {
            LiveValue::Text(text) if text.len() <= MAX_TEXT => text.clone(),
            _ => return Err(self.wrong(9, "a text of at most 511 bytes")),
        };
        let seconds = match self.number_or(10, f32::INFINITY)? {
            x if x > 0.0 => x,
            _ => return Err(self.wrong(10, "a time above 0")),
        };
        let now = self.eng.clock();
        let mut slots: Vec<u8> = only
            .map_or(0..self.eng.max_clients(), |s| s..s + 1)
            .collect();
        slots.retain(|s| {
            let here = only.is_some() || self.eng.is_client_active(*s);
            here && !self.eng.is_fake_client(*s)
        });
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let core = &mut *core;
        let mut seen = 0;
        for slot in slots {
            let screen = core.classes.huds.players.entry(slot).or_default();
            let own = |t: &Text| t.name == name && t.mod_id == self.mod_id;
            let at = screen.texts.iter().position(own);
            let old = at.map(|at| screen.texts.remove(at));
            if screen.texts.len() >= MAX_TEXTS {
                return Err(LiveError::value(format!(
                    "this player has {MAX_TEXTS} texts already"
                )));
            }
            let new = Text {
                mod_id: self.mod_id.to_string(),
                name: name.clone(),
                text: text.clone(),
                look: look.clone(),
                priority,
                until: now + f64::from(seconds),
                channel: old.as_ref().and_then(|t| t.channel),
                send_at: now,
                seen: old.is_some_and(|t| t.seen),
            };
            screen.texts.push(new);
            screen.arrange(now, |c| core.screens.has_line(slot, c));
            seen += i64::from(screen.texts.iter().any(|t| own(t) && t.channel.is_some()));
        }
        Ok(seen.into())
    }

    /// The hud, `player`: without a player for all.
    fn hud_clear(&mut self) -> Answer {
        let (name, _, _) = self.hud()?;
        let only = self.player_or_none(8)?;
        self.classes(|c| {
            for (slot, screen) in &mut c.huds.players {
                if only.is_none_or(|s| s == *slot) {
                    screen.remove(|t| t.name == name && t.mod_id == self.mod_id);
                }
            }
        });
        Ok(LiveValue::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(name: &str, priority: i64, until: f64) -> Text {
        Text {
            mod_id: "m".to_string(),
            name: name.to_string(),
            text: name.to_string(),
            look: Look::default(),
            priority,
            until,
            channel: None,
            send_at: 0.0,
            seen: false,
        }
    }

    fn places(screen: &Screen) -> Vec<Option<u8>> {
        screen.texts.iter().map(|t| t.channel).collect()
    }

    #[test]
    fn channels_go_to_the_highest_priority() {
        let mut s = Screen {
            texts: (0..4).map(|i| text("low", i, 100.0)).collect(),
            ..Screen::default()
        };
        s.arrange(1.0, |_| false);
        assert_eq!(places(&s), [Some(1), Some(2), Some(3), Some(4)]);
        assert_eq!(s.due(0, 1.0).len(), 4);
        s.texts.push(text("same", 0, 100.0));
        s.texts.push(text("high", 9, 5.0));
        s.arrange(2.0, |_| false);
        // The lowest waits now, and is back when there is a place again.
        assert_eq!(places(&s), [None, Some(2), Some(3), Some(4), None, Some(1)]);
        assert_eq!(s.due(0, 2.0).len(), 1);
        s.arrange(5.0, |_| false);
        assert_eq!(places(&s), [Some(1), Some(2), Some(3), Some(4), None]);
        assert_eq!(s.due(0, 5.0)[0].text, "low");
    }

    #[test]
    fn a_text_goes_out_of_the_way_of_others() {
        let mut huds = Huds::default();
        let mut s = Screen {
            texts: vec![text("a", 0, 100.0)],
            ..Screen::default()
        };
        s.arrange(1.0, |c| c == 4);
        assert_eq!(places(&s), [Some(3)]);
        huds.players.insert(0, s);
        let other = message(0, 3, "x", &Look::default(), 5.0);
        huds.other_text(&other, 2.0, 8);
        let s = huds.players.get_mut(&0).unwrap();
        s.arrange(2.0, |c| c == 4);
        assert_eq!(places(s), [Some(2)]);
        // The other text is over: nothing moves for it.
        s.arrange(9.0, |_| false);
        assert_eq!(places(s), [Some(2)]);
        assert_eq!(s.due(0, 9.0)[0].channel, 2);
        // Emptied when it is taken away.
        huds.forget_mod("m");
        let gone = &huds.players.get_mut(&0).unwrap().due(0, 9.0)[0];
        assert_eq!((gone.channel, gone.text.as_str()), (2, ""));
    }

    #[test]
    fn a_text_that_stays_is_sent_again() {
        let mut s = Screen {
            texts: vec![text("a", 0, f64::INFINITY)],
            ..Screen::default()
        };
        s.arrange(0.0, |_| false);
        assert_eq!(s.due(0, 0.0)[0].hold, 240.0);
        assert!(s.due(0, 200.0).is_empty());
        assert_eq!(s.due(0, 239.5)[0].hold, 240.0);
    }
}
