//! The menu a player looks at, whoever shows it.

use cs_mod_api::Permission::Menus;
use cs_mod_api::services::CoveredMenu;

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("player_open_menu", Menus, Live, |c| {
        let slot = c.player(0)?;
        Ok(c.open_menu(slot).map_or(LiveValue::None, |open| {
            let owner = open.owner.map_or(LiveValue::None, LiveValue::Text);
            LiveValue::List(vec![owner, open.title.into(), i64::from(open.page).into()])
        }))
    }),
    ("player_close_menu", Menus, Live, |c| {
        let slot = c.player(0)?;
        c.close_menu(slot)
    }),
];

/// The menus of the game by the numbers of `m_iMenu`.
const OF_THE_GAME: [&str; 15] = [
    "",
    "team",
    "team",
    "class",
    "buy",
    "buy_pistol",
    "buy_rifle",
    "buy_machinegun",
    "buy_shotgun",
    "buy_smg",
    "buy_item",
    "radio1",
    "radio2",
    "radio3",
    "buy_window",
];
/// Panels of the client, which nothing the server sends closes.
const PANELS: [&str; 3] = ["team", "class", "buy_window"];

struct Open {
    /// The plugin that shows it, `None` for the game.
    owner: Option<String>,
    title: String,
    page: u16,
}

/// Two plugins that show their menu again whenever it is covered would never end: each hears of
/// that only once in so many seconds for a player.
const ONCE_IN: f64 = 1.0;

/// A plugin that has heard that its menu was covered.
pub(super) struct Told {
    slot: u8,
    owner: String,
    at: f64,
}

pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let closed = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        let mut closed = {
            let menus = &mut core.services.lock().menus;
            menus.expire(eng.clock());
            menus.take_covered()
        };
        let (now, told) = (eng.time(), &mut core.classes.covered_menus);
        told.retain(|told| (0.0..ONCE_IN).contains(&(now - told.at)));
        closed.retain(|menu| {
            let of_it = |told: &Told| told.slot == menu.slot && told.owner == menu.owner_id;
            let again = !menu.closed && told.iter().any(of_it);
            if !menu.closed && !again {
                told.push(Told {
                    slot: menu.slot,
                    owner: menu.owner_id.clone(),
                    at: now,
                });
            }
            !again
        });
        closed
    };
    for menu in closed {
        let game = game.as_deref_mut();
        leave_menu(core_arc, game, eng, menu);
    }
    let core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
    let waits = |menu| core.screens.waits_with_menu(menu);
    core.services.lock().menus.sweep(waits);
}

/// Tells the plugin of a menu that the player chose to leave it.
fn leave_menu(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    closed: CoveredMenu,
) {
    let (slot, menu, cb) = (closed.slot, closed.menu_id, closed.callback_id);
    match closed.owner_runtime {
        PluginRuntimeKind::Host => super::chose_in_menu(core_arc, slot, menu, None),
        PluginRuntimeKind::Wasm | PluginRuntimeKind::Python => {
            let owner = &closed.owner_id;
            dispatch_menu_callback_core(core_arc, game, eng, owner, cb, slot, menu, MENU_EXIT, "")
        }
        _ => {}
    }
}

/// The player looks at a menu of a plugin now: the keys are not for one of the game any more. Its
/// panels stay, they have no keys.
pub(in crate::server_host) fn leave_menu_of_game(
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    slot: u8,
) {
    let Some(g) = game else {
        return;
    };
    let (id, mut hooks) = (u16::from(slot) + 1, GameStateAmxxHooks(g));
    let shown = hooks.ent_data(id, eng, "m_iMenu", 0);
    let shown = shown.and_then(|menu| OF_THE_GAME.get(usize::try_from(menu).ok()?));
    if shown.is_some_and(|menu| !menu.is_empty() && !PANELS.contains(menu)) {
        hooks.set_ent_data(id, eng, "m_iMenu", 0, 0);
    }
}

/// The slots in the bits of `EngineApi::receivers`.
pub(super) fn slots(bits: u32) -> impl Iterator<Item = u8> {
    (0..32).filter(move |slot| bits & (1 << slot) != 0)
}

/// A message to players: a menu of somebody else takes the place of ours on the screen.
pub(in crate::server_host) fn note_menu(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    eng: &EngineApi<'_>,
    dest: MsgDest,
) {
    if !crate::menu::is_managed()
        // Taken while the host does something itself; it shows no menu of others then.
        && let Ok(core) = core_arc.try_lock()
    {
        for slot in slots(eng.receivers(dest)) {
            core.services.lock().menus.cover(slot);
        }
    }
}

impl Call<'_, '_> {
    fn open_menu(&mut self, slot: u8) -> Option<Open> {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let of_host = {
            let menus = &core.services.lock().menus;
            let shown = menus.player_menu_info(slot);
            shown.and_then(|(id, page)| {
                let menu = menus.menu(id)?;
                let (owner, title) = (menu.owner_id.clone(), menu.title.clone());
                let owner = Some(owner);
                Some(Open { owner, title, page })
            })
        };
        let amxx = core.amxx.clone();
        drop(core);
        of_host
            .or_else(|| {
                // Not there while an AMXX plugin is the one that calls.
                let shown = amxx?.try_lock().ok()?.shown_menu(slot, self.eng.clock())?;
                Some(Open {
                    owner: Some(shown.0),
                    title: shown.1,
                    page: shown.2 as u16,
                })
            })
            .or_else(|| {
                let id = u16::from(slot) + 1;
                let menu = self.with_hooks(|eng, h| h.ent_data(id, eng, "m_iMenu", 0))?;
                let title = OF_THE_GAME.get(usize::try_from(menu).ok()?)?;
                (!title.is_empty()).then(|| Open {
                    owner: None,
                    title: title.to_string(),
                    page: 0,
                })
            })
    }

    /// Whether a menu was closed. Its plugin hears it as if the player had left it.
    fn close_menu(&mut self, slot: u8) -> Answer {
        let Some(open) = self.open_menu(slot) else {
            return Ok(false.into());
        };
        if open.owner.is_none() {
            if PANELS.contains(&open.title.as_str()) {
                return Ok(false.into());
            }
            let id = u16::from(slot) + 1;
            self.with_hooks(|eng, h| h.set_ent_data(id, eng, "m_iMenu", 0, 0));
        } else {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            core.services.lock().menus.close(slot);
        }
        // AMX Mod X sees this and closes its own menu.
        crate::menu::close_client_menu(self.eng, slot);
        Ok(true.into())
    }
}
