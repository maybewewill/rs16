//! `query_client_cvar`: what a client has set a cvar to, by its own answer.

use cs_engine::EngineApi;
use cs_engine::consts::FL_FAKECLIENT;

use crate::natives::{AmxxCsHooks, AmxxNativeDispatch};
use crate::plugins::Arg;
use crate::runtime::AmxxRuntime;
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

/// A question that a client has not answered yet.
#[derive(Debug)]
pub(crate) struct Query {
    number: i32,
    slot: u8,
    plugin: usize,
    callback: String,
    params: Vec<i32>,
}

#[derive(Debug, Default)]
pub(crate) struct Queries {
    open: Vec<Query>,
    last: i32,
}

impl Queries {
    pub(crate) fn forget_client(&mut self, slot: u8) {
        self.open.retain(|q| q.slot != slot);
    }
}

fn query(d: &mut AmxxNativeDispatch<'_, '_>, vm: &mut PawnVm, p: i32) -> Result<i32, AmxError> {
    let id = vm.param(p, 1)?;
    let Some(slot) = d.valid_slot(id) else {
        return Err(AmxError::Native(format!("Invalid player id {id}")));
    };
    let bot = d
        .eng
        .ent(d.eng.client_edict(slot))
        .is_some_and(|v| v.flags & FL_FAKECLIENT != 0);
    if d.connected_slot(id).is_none() || bot {
        let text = format!("Player {id} is either not connected or a bot");
        return Err(AmxError::Native(text));
    }
    let cvar = vm.param_string(p, 2)?;
    let callback = vm.param_string(p, 3)?;
    if vm.find_public(&callback).is_none() {
        return Err(AmxError::Native(format!(
            "Function \"{callback}\" is not present"
        )));
    }
    let from = vm.param_or(p, 5, 0)?;
    let params = (0..vm.param_or(p, 4, 0)?.max(0))
        .map(|i| vm.read_cell(from + i * 4))
        .collect::<Result<_, _>>()?;
    let queries = &mut d.state.client_cvars;
    queries.last = queries.last.wrapping_add(1).max(1);
    let number = queries.last;
    queries.open.push(Query {
        number,
        slot,
        plugin: d.plugin_idx,
        callback,
        params,
    });
    d.eng.query_client_cvar(slot, number, &cvar);
    Ok(1)
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[("query_client_cvar", query)];

impl AmxxRuntime {
    /// A client's answer to the question `number`.
    pub fn on_client_cvar(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
        number: i32,
        cvar: &str,
        value: &str,
    ) {
        let open = &mut self.state.client_cvars.open;
        let Some(at) = open
            .iter()
            .position(|q| q.number == number && q.slot == slot)
        else {
            return;
        };
        let query = open.remove(at);
        let mut args = vec![
            Arg::Cell(i32::from(slot) + 1),
            Arg::text(cvar.as_bytes(), None),
            Arg::text(value.as_bytes(), None),
        ];
        if !query.params.is_empty() {
            args.push(Arg::Cells(query.params, None));
        }
        self.with_host(eng, hooks, |host, vm| {
            host.call_public(vm, query.plugin, &query.callback, &mut args)
        });
    }
}
