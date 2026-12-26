//! What the bots know and do, as a copy that can be put back: for a game that goes back in time.

use super::*;

/// Everything the bots know and are doing. Cheap to copy: the map is shared, and what the bots note
/// on it is shared until it changes. Not in it: settings, profiles, and where the mesh is kept.
#[derive(Debug, Clone)]
pub struct BotsState {
    map_name: String,
    nav_mesh: Option<NavMesh>,
    slots: [Option<BotSlot>; MAX_PLAYERS],
    incoming_radios: Vec<IncomingRadio>,
    next_radio_seq: u64,
    last_team_radio_time: [f64; 2],
    last_team_event_time: [HashMap<BotChatterEvent, f64>; 2],
    sound_events: Vec<SoundEvent>,
    smoke_clouds: Vec<TrackedSmoke>,
    voice_end: [f64; MAX_PLAYERS],
    next_quota_check: f64,
    smarts: smart::Smarts,
}

impl BotManager {
    pub fn snapshot(&self) -> BotsState {
        // Every field has a name here, so that a new one cannot be forgotten.
        let Self {
            quota_enabled: _,
            settings: _,
            profile_db: _,
            chatter_db: _,
            loaded_profile_db_name: _,
            profile_db_from_file: _,
            nav_mesh,
            nav_map_name,
            nav_loaded_from_file: _,
            nav_loaded_from_cache: _,
            #[cfg(not(target_arch = "wasm32"))]
                nav_cache_dir_override: _,
            nav_cache_storage: _,
            nav_edit_marked_area: _,
            nav_edit_begin_pos: _,
            nav_edit_selected_corner: _,
            nav_paint_place: _,
            nav_place_mode: _,
            nav_place_painting: _,
            incoming_radios,
            next_radio_seq,
            last_team_radio_time,
            last_team_event_time,
            sound_events,
            smoke_clouds,
            voice_banks: _,
            voice_end,
            next_quota_check,
            slots,
            next_bot_id: _,
            path_scratch: _,
            ladders: _,
            nav_in_background: _,
            nav_missing: _,
            #[cfg(not(target_arch = "wasm32"))]
                nav_job: _,
            smarts,
            smart_scratch: _,
        } = self;
        BotsState {
            map_name: nav_map_name.clone(),
            nav_mesh: nav_mesh.clone(),
            slots: slots.clone(),
            incoming_radios: incoming_radios.clone(),
            next_radio_seq: *next_radio_seq,
            last_team_radio_time: *last_team_radio_time,
            last_team_event_time: last_team_event_time.clone(),
            sound_events: sound_events.clone(),
            smoke_clouds: smoke_clouds.clone(),
            voice_end: *voice_end,
            next_quota_check: *next_quota_check,
            smarts: smarts.clone(),
        }
    }

    /// Puts `state` back. A bot that came since then keeps what it knows now, and one that left does
    /// not come back. A state of another map is left alone.
    pub fn restore(&mut self, state: &BotsState) {
        if state.map_name != self.nav_map_name {
            return;
        }
        let state = state.clone();
        for (now, then) in self.slots.iter_mut().zip(state.slots) {
            if now.as_ref().map(|b| b.id) == then.as_ref().map(|b| b.id) {
                *now = then;
            }
        }
        self.nav_mesh = state.nav_mesh;
        self.incoming_radios = state.incoming_radios;
        self.next_radio_seq = state.next_radio_seq;
        self.last_team_radio_time = state.last_team_radio_time;
        self.last_team_event_time = state.last_team_event_time;
        self.sound_events = state.sound_events;
        self.smoke_clouds = state.smoke_clouds;
        self.voice_end = state.voice_end;
        self.next_quota_check = state.next_quota_check;
        self.smarts = state.smarts;
    }
}

impl BotSlot {
    /// The clock went back and the bot did not: its times are in the future, where it would stand
    /// and wait for them. It thinks anew, with what it has bought.
    pub(super) fn live_again(&mut self, now: f64, settings: &BotSettings) {
        if f64::from(self.prev_cmd_time) <= now + 0.5 {
            return;
        }
        let turn = self.id as usize;
        let new = Self::new(self.id, turn, now, self.profile.clone(), settings, self.id);
        let buy = match self.buy.done() {
            true => std::mem::take(&mut self.buy),
            false => new.buy.clone(),
        };
        let order = self.order;
        *self = Self { buy, order, ..new };
    }
}

pub fn snapshot(g: &GameState) -> BotsState {
    g.bots.snapshot()
}

pub fn restore(g: &mut GameState, state: &BotsState) {
    g.bots.restore(state);
}
