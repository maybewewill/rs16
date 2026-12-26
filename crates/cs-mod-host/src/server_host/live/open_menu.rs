//! The menu a player looks at, whoever shows it.

use cs_mod_api::Permission::Menus;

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

/// A menu that was closed: its plugin hears it with the next frame.
pub(super) struct Closed {
    slot: u8,
    menu: u32,
    owner: String,
    runtime: PluginRuntimeKind,
    cb: i32,
}

pub(super) fn tick(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    mut game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
) {
    let closed = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut core.classes.closed_menus)
    };
    for menu in closed {
        let game = game.as_deref_mut();
        leave_menu(core_arc, game, eng, menu);
    }
}

/// Tells the plugin of a menu that the player chose to leave it.
fn leave_menu(
    core_arc: &Arc<Mutex<ServerModHostCore>>,
    game: Option<&mut GameState>,
    eng: &mut EngineApi<'_>,
    closed: Closed,
) {
    let Closed {
        slot, menu, owner, ..
    } = closed;
    match closed.runtime {
        PluginRuntimeKind::Host => super::chose_in_menu(core_arc, slot, menu, None),
        PluginRuntimeKind::Wasm | PluginRuntimeKind::Python => dispatch_menu_callback_core(
            core_arc, game, eng, &owner, closed.cb, slot, menu, MENU_EXIT, "",
        ),
        _ => {}
    }
}

/// The menu of one of our plugins is not open any more, and the plugin hears it.
fn drop_menu(core: &mut ServerModHostCore, slot: u8) {
    let closed = {
        let menus = &mut core.services.lock().menus;
        let Some((id, _)) = menus.player_menu_info(slot) else {
            return;
        };
        let closed = menus.menu(id).map(|menu| Closed {
            slot,
            menu: id,
            owner: menu.owner_id.clone(),
            runtime: menu.owner_runtime,
            cb: menu.callback_id,
        });
        menus.clear_slot(slot);
        closed
    };
    core.classes.closed_menus.extend(closed);
}

/// A message to a player: a menu of somebody else takes the place of ours on the screen.
pub(in crate::server_host) fn note_menu(core_arc: &Arc<Mutex<ServerModHostCore>>, dest: MsgDest) {
    if let MsgDest::One(slot) = dest
        && !crate::menu::is_managed()
        // Taken while the host does something itself; it shows no menu of others then.
        && let Ok(mut core) = core_arc.try_lock()
    {
        drop_menu(&mut core, slot);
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
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            drop_menu(&mut core, slot);
        }
        // AMX Mod X sees this and closes its own menu.
        crate::menu::close_client_menu(self.eng, slot);
        Ok(true.into())
    }
}
