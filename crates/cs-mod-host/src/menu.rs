//! Host-managed paginated GoldSrc `ShowMenu` manager (`1..7`, `8. Back`, `9. More`, `0. Exit`,
//! authentic CS 1.6 `\y`/`\w`/`\r`/`\d`/`\R` styling) with multi-part wire chunking so menus
//! never truncate on the 175-byte `ShowMenu` packet limit.

use std::cell::Cell;

use cs_engine::{EngineApi, MsgDest};
use cs_proto48::usermsg::CsUserMsg;

pub use cs_mod_api::services::{
    MAX_MENU_BYTES, ManagedMenu, MenuManager, MenuSelectOutcome, RenderedMenu, mprop,
};

/// Maximum UTF-8 bytes sent in a single `ShowMenu` chunk (matching AMX Mod X `show_menu` /
/// HLSDK `ShowMenu` 175-byte safety ceiling so 255-byte usermsg limit is never exceeded).
const MAX_SHOW_MENU_CHUNK_BYTES: usize = 175;

thread_local! {
    static MANAGED: Cell<bool> = const { Cell::new(false) };
}

/// Whether the menu that goes out is one of [`MenuManager`].
pub(crate) fn is_managed() -> bool {
    MANAGED.get()
}

/// Emits a [`RenderedMenu`] to its target slot.
pub fn send_rendered_menu(eng: &mut EngineApi<'_>, rendered: &RenderedMenu) {
    let outer = MANAGED.replace(true);
    send_menu_text(
        eng,
        rendered.slot,
        rendered.keys_bitmask,
        rendered.time_sec,
        &rendered.text,
    );
    MANAGED.set(outer);
}

/// Sends a menu as `ShowMenu`: a longer text goes in parts, all but the last marked `multipart`.
pub fn send_menu_text(eng: &mut EngineApi<'_>, slot: u8, keys: u16, time_sec: i8, text: &str) {
    let mut rest = text;
    loop {
        let (part, next) = rest.split_at(rest.floor_char_boundary(MAX_SHOW_MENU_CHUNK_BYTES));
        let _ = eng.send_usermsg(
            MsgDest::One(slot),
            &CsUserMsg::ShowMenu {
                keys_bitmask: keys,
                display_time: time_sec,
                multipart: !next.is_empty(),
                text: part.to_string(),
            },
        );
        rest = next;
        if rest.is_empty() {
            return;
        }
    }
}

/// Closes any open text menu on `slot` by sending an empty `ShowMenu`.
pub fn close_client_menu(eng: &mut EngineApi<'_>, slot: u8) {
    let _ = eng.send_usermsg(
        MsgDest::One(slot),
        &CsUserMsg::ShowMenu {
            keys_bitmask: 0,
            display_time: 0,
            multipart: false,
            text: String::new(),
        },
    );
}
