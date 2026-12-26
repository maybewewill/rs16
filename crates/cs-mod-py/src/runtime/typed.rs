//! Lines that who runs the server types, see `cs_mod_host::server_host::PythonLines`: the value of
//! a line is shown, an error is short, and names stay until the next line.

use std::time::Duration;

use super::*;
use crate::vm::RegisteredPyHook;

/// The longest text one line may show.
const MAX_SHOWN: usize = 8 * 1024;
/// Most objects of one value that get their names.
const MAX_LABELS: usize = 1024;
/// So long the server may stand still for one line. Without optimization everything takes longer.
const MAX_TIME: Duration = Duration::from_millis(if cfg!(debug_assertions) { 2000 } else { 50 });

impl PyModInstance {
    /// Runs `text` with the names of the lines before. An error is part of the answer, not an
    /// error of the plugin: a mistyped name fills no fault dump and stops nothing. `file` is empty
    /// for a typed line.
    pub(super) fn run_typed(
        &mut self,
        file: &str,
        text: &str,
        ctx: &ModExecContext<'_>,
    ) -> ModCallOutcome {
        self.vm.reset_fuel_and_time(ctx.fuel_budget, MAX_TIME);
        let mut bridge = make_bridge(
            &self.mod_id,
            self.permissions,
            &self.http_hosts,
            &self.services,
            self.rpc_dispatcher.as_ref(),
            self.runtime_kind,
            ctx,
        );
        let had = (
            self.vm.hooks.len(),
            self.vm.chat_commands.len(),
            self.vm.console_commands.len(),
        );
        let result = parse_source(file, text)
            .and_then(|program| self.vm.exec_typed(file, &program, &mut bridge));
        let mut shown = std::mem::take(&mut bridge.logs);
        match result {
            Ok(PyVal::None) => {}
            Ok(value) => {
                self.vm.labels = labels(&self.vm, &value, &bridge.snapshot);
                shown.push(self.vm.val_to_repr(&value));
                self.vm.labels.clear();
            }
            Err(error) => shown.push(short(&error)),
        }
        // What a plugin says while it is loaded, a line may say at any time.
        let hooks = self.new_hooks(had, &mut bridge);
        for t in std::mem::take(&mut self.vm.startup_timers) {
            bridge.timers.push(TimerRequest {
                local_id: t.local_id,
                delay_ms: t.delay_ms,
                repeat: t.repeat,
                cb_id: t.cb_id,
                arg: t.arg,
            });
        }
        let mut done = finish_outcome(&mut self.vm, bridge, HookAction::Continue, hooks);
        done.answer = LiveValue::Text(cut(shown.join("\n")));
        done
    }

    fn new_hooks(
        &self,
        (hooks, chat, console): (usize, usize, usize),
        bridge: &mut HostBridge<'_>,
    ) -> Vec<HookRegistration> {
        let wanted = |h: &RegisteredPyHook| HookRegistration {
            hook: h.hook,
            phase: h.phase,
            priority: h.priority,
        };
        let mut new: Vec<_> = self.vm.hooks.iter().skip(hooks).map(wanted).collect();
        let mut pre = |hook| {
            new.push(HookRegistration {
                hook,
                phase: HookPhase::Pre,
                priority: 0,
            });
        };
        if self.vm.chat_commands.len() > chat {
            pre(HookId::PlayerSay);
        }
        if self.vm.console_commands.len() > console {
            pre(HookId::ClientCommand);
            pre(HookId::ServerCommand);
        }
        for command in self.vm.console_commands.iter().skip(console) {
            for name in &command.commands {
                let name = name.clone();
                bridge.ops.push(EngineOp::RegisterCommand { name });
            }
        }
        new
    }
}

/// An error in one line: the place, if it is not the typed line itself, and what is wrong.
fn short(error: &PyError) -> String {
    let what = match (error, error.message_text()) {
        (PyError::OutOfFuel { .. }, _) => {
            "stopped: it took too long (a loop without an end?)".to_string()
        }
        (_, text) if text.is_empty() => error.exception_kind().to_string(),
        (_, text) => format!("{}: {text}", error.exception_kind()),
    };
    let (file, line, inside) = match (error, error.frames().last()) {
        (PyError::Syntax { file, line, .. }, _) => (file.as_str(), *line, ""),
        (_, Some(f)) if f.func_name != "<module>" => (&*f.file, f.line, f.func_name.as_str()),
        (_, Some(f)) => (&*f.file, f.line, ""),
        (_, None) => ("", 0, ""),
    };
    let place = match (file, inside) {
        ("", "") => String::new(),
        ("", inside) => format!("in {inside}: "),
        (file, "") => format!("{file}, line {line}: "),
        (file, inside) => format!("{file}, line {line}, in {inside}: "),
    };
    match error {
        PyError::Syntax { col, .. } if file.is_empty() => format!("{what} (letter {col})"),
        _ => format!("{place}{what}"),
    }
}

/// How the players and entities in `value` are shown: by what they are, not by their number alone.
fn labels(vm: &PyVm, value: &PyVal, game: &View<'_>) -> BTreeMap<i64, String> {
    let mut all = BTreeMap::new();
    let mut waiting = vec![value.clone()];
    let mut seen = 0;
    while let Some(value) = waiting.pop() {
        seen += 1;
        if seen > MAX_LABELS {
            break;
        }
        let id = match value {
            PyVal::Handle(id) => id,
            PyVal::Tuple(items) => {
                waiting.extend(items.iter().take(MAX_LABELS).cloned());
                continue;
            }
            _ => continue,
        };
        match vm.heap.get(id) {
            Some(HeapObj::List(items)) => waiting.extend(items.iter().take(MAX_LABELS).cloned()),
            Some(HeapObj::Dict(entries)) => {
                waiting.extend(entries.iter().take(MAX_LABELS).map(|(_, v)| v.clone()));
            }
            Some(HeapObj::Native(NativeObjKind::Player(slot))) => {
                all.insert(i64::from(*slot) + 1, player_label(game, *slot));
            }
            Some(HeapObj::Native(NativeObjKind::Entity(number))) => {
                all.insert(*number, entity_label(game, *number));
            }
            _ => {}
        }
    }
    all
}

fn player_label(game: &View<'_>, slot: u8) -> String {
    let Some(c) = game.client(slot).filter(|c| c.active) else {
        return format!("<Player {slot}, not there>");
    };
    let team = ["no team", "T", "CT", "spectator"];
    let team = team.get(usize::from(c.team)).unwrap_or(&"no team");
    let state = match c.alive {
        true => format!("{} hp", c.health.round()),
        false => "dead".to_string(),
    };
    let bot = if c.is_bot { ", bot" } else { "" };
    format!("<Player {slot} '{}', {team}, {state}{bot}>", c.name)
}

fn entity_label(game: &View<'_>, number: i64) -> String {
    let index = (number & 0xffff) as u16;
    // A number without a serial means who has the place now.
    let same = |handle: i64| handle == number || number < 0x1_0000;
    match game.entity(index).filter(|e| same(e.handle())) {
        Some(e) => {
            let [x, y, z] = e.origin.map(f32::round);
            format!("<Entity {index} {} at ({x}, {y}, {z})>", e.classname)
        }
        None => format!("<Entity {index}, gone>"),
    }
}

fn cut(mut text: String) -> String {
    if text.len() > MAX_SHOWN {
        let all = text.len();
        text.truncate(text.floor_char_boundary(MAX_SHOWN));
        text.push_str(&format!("... ({all} letters)"));
    }
    text
}
