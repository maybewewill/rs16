//! The window that finds a server by its address (`CDialogAddServer` of ServerBrowser.dll,
//! 0x10008110).

use std::net::Ipv4Addr;
use std::sync::mpsc;

use egui::{Key, Order, Rect, Vec2};

use super::window::compare;
use super::{Column, RefreshMsg, ServerBrowserEntry, ServerBrowserRenderCtx, ServerBrowserUi};
use crate::ui::vgui2::{
    DialogLook, DialogState, MessageTexts, TrackerColumn, TrackerCtx, TrackerForm, TrackerListView,
    VguiRuntime, WindowParts, draw_property_sheet, draw_tracker_list_view, localized,
};

const RES: &str = "servers/DialogAddServer.res";

/// The name of its area in egui.
pub(super) const AREA: &str = "cs16_vgui_add_server";

/// The size of the layout file.
const SIZE: [f32; 2] = [572.0, 480.0];
/// Where its list begins; the window ends there until servers are looked for.
const LIST_TOP: f32 = 205.0;
const LIST_TALL: f32 = 216.0;

/// The port of a server that no address names.
const PORT: u16 = 27015;

/// Host and port of an address the player typed.
fn split_address(text: &str) -> Option<(&str, Option<u16>)> {
    let text = text.trim();
    let (host, port) = match text.rsplit_once(':') {
        Some((host, port)) => (host, Some(port.parse().ok().filter(|port| *port != 0)?)),
        None => (text, None),
    };
    let numbers = host.chars().all(|c| c.is_ascii_digit() || c == '.');
    let name = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
    let good = if numbers {
        host.parse::<Ipv4Addr>().is_ok()
    } else {
        host.chars().all(name)
    };
    good.then_some((host, port))
}

/// The address of a server as the lists keep it.
pub(super) fn full_address(text: &str) -> Option<String> {
    let (host, port) = split_address(text)?;
    Some(format!("{host}:{}", port.unwrap_or(PORT)))
}

/// The addresses where "Find games" looks for servers: without a port those that servers take
/// (0x10011030).
fn places_to_ask(text: &str) -> Vec<String> {
    let Some((host, port)) = split_address(text) else {
        return Vec::new();
    };
    let ports = match port {
        Some(port) => vec![port],
        None => (0..6)
            .flat_map(|i| [PORT + i, 26900 + i])
            .chain([4242, 27215])
            .collect(),
    };
    let ports = ports.into_iter();
    ports.map(|port| format!("{host}:{port}")).collect()
}

/// The open window.
#[derive(Default)]
pub struct AddServerUi {
    window: DialogState,
    address: String,
    /// The servers that have answered, with their bots, once they were asked.
    found: Option<Vec<(ServerBrowserEntry, u8)>>,
    /// The address they were asked by.
    asked: String,
    answers: Option<mpsc::Receiver<RefreshMsg>>,
    selected: Option<usize>,
}

impl AddServerUi {
    /// Asks the servers at the address (0x100091b0).
    fn find(&mut self) {
        self.found = Some(Vec::new());
        self.selected = None;
        self.asked.clone_from(&self.address);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = mpsc::channel();
            let places = places_to_ask(&self.address);
            let ask = move || super::ask_servers(&places, false, &tx);
            let thread = std::thread::Builder::new().name("sb-find".into());
            self.answers = thread.spawn(ask).ok().map(|_| rx);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = places_to_ask(&self.address);
    }

    fn poll(&mut self) {
        let Some(rx) = &self.answers else {
            return;
        };
        let found = self.found.get_or_insert_default();
        loop {
            match rx.try_recv() {
                Ok(RefreshMsg::Server { entry, bots, .. }) => found.push((entry, bots)),
                Ok(_) => {}
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        self.answers = None;
    }

    fn show_found(
        &mut self,
        ui: &mut egui::Ui,
        rt: &mut VguiRuntime,
        form: &TrackerForm<'_>,
        place: Rect,
    ) {
        let text = |token: &str, name: &str| localized(form.loc, token, name);
        // The order of the columns is another one than in the lists of the browser.
        let heads = [
            (Column::Password, 16.0, "Password", "Password"),
            (Column::Bots, 16.0, "Bots", "Bots"),
            (Column::Secure, 16.0, "Secure", "Secure"),
            (Column::Players, 60.0, "Players", "Players"),
            (Column::Name, 20.0, "Servers", "Servers"),
            (Column::Address, 60.0, "IPAddress", "IP Address"),
            (Column::Game, 150.0, "Game", "Game"),
            (Column::Map, 80.0, "Map", "Map"),
            (Column::Ping, 60.0, "Latency", "Latency"),
        ];
        let titles = heads.map(|(_, _, token, name)| {
            let token = format!("#ServerBrowser_{token}");
            text(&token, name)
        });
        let mut columns = Vec::new();
        for ((column, width, ..), title) in heads.iter().zip(&titles) {
            columns.push(TrackerColumn {
                grows: *column == Column::Name,
                hidden: *column == Column::Address,
                icon: match column {
                    Column::Password => "servers/icon_password_column",
                    Column::Bots => "servers/icon_bots_column",
                    Column::Secure => "servers/icon_robotron_column",
                    _ => "",
                },
                pictures: match column {
                    Column::Password => &["servers/icon_password"],
                    Column::Secure => &["servers/icon_robotron"],
                    _ => &[],
                },
                ..TrackerColumn::new(title, *width)
            });
        }
        let found = self.found.as_deref().unwrap_or_default();
        let rows: Vec<Vec<String>> = found
            .iter()
            .map(|(server, bots)| {
                let cells = super::cells(server, *bots, 0);
                heads
                    .map(|(column, ..)| cells[column as usize].clone())
                    .to_vec()
            })
            .collect();
        let by = |column: usize, a: usize, b: usize| {
            let ((a, bots_a), (b, bots_b)) = (&found[a], &found[b]);
            compare(heads[column].0, [a, b], [*bots_a, *bots_b], [0, 0])
        };
        let empty = if self.answers.is_some() {
            String::new()
        } else {
            text(
                "#ServerBrowser_ServerNotResponding",
                "Server is not responding.",
            )
        };
        let list = TrackerListView {
            empty_text: &empty,
            font: "DefaultSmall",
            compare: Some(&by),
            sorted_by: &[8],
            ..TrackerListView::new(&columns, &rows)
        };
        draw_tracker_list_view(
            ui,
            rt,
            &form.tc,
            "Servers",
            place,
            &list,
            &mut self.selected,
        );
    }
}

impl ServerBrowserUi {
    /// Draws the window if it is open, and the message after a wrong address.
    pub(super) fn show_add_server(
        &mut self,
        rt: &mut VguiRuntime,
        tc: &TrackerCtx<'_>,
        s: &ServerBrowserRenderCtx<'_>,
        over: Rect,
        asleep: bool,
    ) {
        if let Some(mut message) = self.wrong_address.take() {
            let texts = MessageTexts {
                title: &localized(
                    s.loc,
                    "#ServerBrowser_AddServerErrorTitle",
                    "Add server - error",
                ),
                text: &localized(
                    s.loc,
                    "#ServerBrowser_AddServerError",
                    "The server IP address you entered is invalid.",
                ),
                ok: &localized(s.loc, "#MessageBox_OK", "OK"),
                cancel: None,
            };
            let area = "cs16_vgui_add_server_error";
            let answer = message.ask(rt, tc, area, s.steam_icon, &texts);
            if answer.is_none() && !tc.ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.wrong_address = Some(message);
            }
            return;
        }
        let Some(mut add) = self.add_server.take() else {
            return;
        };
        if let Some(vfs) = s.vfs {
            rt.load_res(vfs, RES);
        }
        add.poll();
        if add.answers.is_some() {
            let soon = std::time::Duration::from_millis(50);
            tc.ctx.request_repaint_after(soon);
        }
        let title = localized(s.loc, "#ServerBrowser_AddServersTitle", "Add Server");
        let tall = if add.found.is_some() {
            tc.t(LIST_TOP) + tc.t(LIST_TALL) + tc.t(50.0)
        } else {
            tc.t(LIST_TOP)
        };
        let look = DialogLook {
            area: AREA,
            order: Order::Foreground,
            title: &title,
            icon: s.steam_icon,
            size: Vec2::new(tc.t(SIZE[0]), tall),
            over: Some(over),
            parts: WindowParts {
                close: true,
                grip: false,
            },
            asleep,
        };
        let mut done = !asleep && tc.ctx.input(|i| i.key_pressed(Key::Escape));
        let mut window = std::mem::take(&mut add.window);
        done |= window.show(rt, tc, &look, |ui, rt, tc, area| {
            let form = TrackerForm::new(rt, tc, s.loc, RES, area).grown_from(SIZE);
            let at = [22.0, 46.0, 330.0, 20.0];
            let token = "#ServerBrowser_EnterIPofServerToAdd";
            form.label(ui, rt, "InfoLabel", token, at);
            let at = [20.0, 74.0, 330.0, 24.0];
            form.entry(ui, rt, "ServerNameText", at, &mut add.address, false, false);
            let at = [22.0, 106.0, 308.0, 74.0];
            form.label(ui, rt, "ExampleLabel", "#ServerBrowser_Examples", at);

            let any = !add.address.is_empty();
            let at = [356.0, 74.0, 190.0, 24.0];
            let token = "#ServerBrowser_AddAddressToFavorites";
            if form.button(ui, rt, "OKButton", token, at, any) {
                self.add_address(&add.address);
                done = true;
            }
            let at = [356.0, 102.0, 190.0, 24.0];
            let token = "#ServerBrowser_FindGames";
            if form.button(ui, rt, "TestServersButton", token, at, any) {
                add.find();
            }
            let at = [482.0, 131.0, 64.0, 24.0];
            done |= form.button(ui, rt, "CancelButton", "#ServerBrowser_Cancel", at, true);
            if add.found.is_none() {
                return;
            }

            let title = localized(
                s.loc,
                "#ServerBrowser_ServersResponding",
                "Servers responding to %s1",
            );
            let tabs = [title.replace("%s1", &add.asked)];
            let place = form.rect("GameTabs", [20.0, LIST_TOP, 526.0, LIST_TALL]);
            let page = draw_property_sheet(ui, rt, tc, place, &tabs, Some(0), 72.0);
            add.show_found(ui, rt, &form, page.rect);
            let at = [336.0, 170.0, 210.0, 24.0];
            let token = "#ServerBrowser_AddSelectedToFavorites";
            let on = add.selected.is_some();
            if form.button(ui, rt, "SelectedOKButton", token, at, on)
                && let (Some(row), Some(found)) = (add.selected.take(), &mut add.found)
            {
                let (server, bots) = found.remove(row);
                self.set_server_bots(server.addr.clone(), bots);
                self.add_favorite(server);
            }
        });
        add.window = window;
        if !done {
            self.add_server = Some(add);
        }
    }

    /// Adds a server by the address the player typed (0x10008b50).
    fn add_address(&mut self, text: &str) {
        let Some(addr) = full_address(text) else {
            self.wrong_address = Some(DialogState::default());
            return;
        };
        let server = ServerBrowserEntry::unknown(addr);
        self.add_favorite(server.clone());
        self.refresh_servers(vec![server]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_gets_the_port_of_the_game() {
        let full = |text| full_address(text);
        assert_eq!(full(" 10.0.0.5 ").as_deref(), Some("10.0.0.5:27015"));
        assert_eq!(full("10.0.0.5:27020").as_deref(), Some("10.0.0.5:27020"));
        assert_eq!(
            full("cs.example.org").as_deref(),
            Some("cs.example.org:27015")
        );
        for wrong in [
            "",
            "10.0.0",
            "10.0.0.5:",
            "10.0.0.5:0",
            "10.0.0.5:70000",
            "a b",
        ] {
            assert_eq!(full(wrong), None, "{wrong:?}");
        }
        assert_eq!(places_to_ask("10.0.0.5:27020"), ["10.0.0.5:27020"]);
        let all = places_to_ask("10.0.0.5");
        assert_eq!(all.len(), 14);
        assert_eq!(
            all[..3],
            ["10.0.0.5:27015", "10.0.0.5:26900", "10.0.0.5:27016"]
        );
    }
}
