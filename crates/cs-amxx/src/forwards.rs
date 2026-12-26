//! Forwards of fakemeta (`register_forward`): which ones the server calls, and the calls that
//! carry a structure.

use cs_engine::{EdictId, EngineApi, FullPackCtx, SoundCall};
use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState, GoldSrcUserCmd};
use tracing::warn;

use crate::fakemeta::{FMRES_IGNORED, FMRES_OVERRIDE, FMRES_SUPERCEDE, fm_forward};
use crate::natives::{AmxxCsHooks, PLUGIN_HANDLED};
use crate::plugins::{Arg, call_from_host};
use crate::runtime::AmxxRuntime;
use crate::structs::CURRENT;

/// The forwards this server calls.
pub(crate) const CALLED: &[i32] = &[
    fm_forward::FM_SET_MODEL,
    fm_forward::FM_EMIT_SOUND,
    fm_forward::FM_SPAWN,
    fm_forward::FM_THINK,
    fm_forward::FM_TOUCH,
    fm_forward::FM_CLIENT_DISCONNECT,
    fm_forward::FM_CLIENT_KILL,
    fm_forward::FM_CLIENT_PUT_IN_SERVER,
    fm_forward::FM_CLIENT_COMMAND,
    fm_forward::FM_SERVER_DEACTIVATE,
    fm_forward::FM_PLAYER_PRE_THINK,
    fm_forward::FM_PLAYER_POST_THINK,
    fm_forward::FM_START_FRAME,
    fm_forward::FM_CLIENT_USER_INFO_CHANGED,
    fm_forward::FM_UPDATE_CLIENT_DATA,
    fm_forward::FM_ADD_TO_FULL_PACK,
    fm_forward::FM_CMD_START,
    fm_forward::FM_CMD_END,
    fm_forward::FM_GET_GAME_DESCRIPTION,
];

/// The forwards a game wrapper asks for before it takes the way through the plugins.
#[derive(Debug, Clone, Copy, Default)]
pub struct StructForwards {
    pub command: bool,
    pub client_data: bool,
    pub full_pack: bool,
}

impl AmxxRuntime {
    /// Calls the `register_forward` hooks of a forward; every hook runs, the strongest answer
    /// counts.
    pub fn dispatch_fm_forward(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        forward_type: i32,
        post: bool,
        args: &[i32],
    ) -> i32 {
        let hooked: Vec<(usize, String)> = self
            .state
            .fakemeta
            .forwards
            .iter()
            .filter(|f| f.forward_type == forward_type && f.post == post)
            .map(|f| (f.plugin_idx, f.callback.clone()))
            .collect();
        let mut highest = FMRES_IGNORED;
        for (plugin_idx, callback) in hooked {
            match self.call_public(plugin_idx, eng, hooks, &callback, args) {
                Ok(ret) => highest = highest.max(ret.unwrap_or(FMRES_IGNORED)),
                Err(err) => {
                    warn!(plugin_idx, callback = %callback, error = %err, "fakemeta forward error");
                }
            }
        }
        highest
    }

    pub fn has_fm_forward(&self, forward_type: i32) -> bool {
        let mut hooked = self.state.fakemeta.forwards.iter();
        hooked.any(|f| f.forward_type == forward_type)
    }

    /// [`Self::dispatch_fm_forward`] for a call that carries text. True: a plugin took its place.
    fn forward_engine_call(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        forward_type: i32,
        post: bool,
        args: &[Arg],
    ) -> bool {
        let hooked: Vec<(usize, String)> = self
            .state
            .fakemeta
            .forwards
            .iter()
            .filter(|f| f.forward_type == forward_type && f.post == post)
            .map(|f| (f.plugin_idx, f.callback.clone()))
            .collect();
        let mut highest = FMRES_IGNORED;
        for (plugin, callback) in hooked {
            let (slots, state) = (&mut self.plugins, &mut self.state);
            let mut args = args.to_vec();
            let ret = call_from_host(slots, state, eng, hooks, plugin, &callback, &mut args);
            highest = highest.max(ret.unwrap_or(FMRES_IGNORED));
        }
        highest >= FMRES_SUPERCEDE
    }

    /// `FM_SetModel`. True: the entity must not get the model.
    pub fn forward_set_model(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ent: EdictId,
        model: &str,
        post: bool,
    ) -> bool {
        let args = [
            Arg::Cell(ent.index.into()),
            Arg::text(model.as_bytes(), None),
        ];
        self.forward_engine_call(eng, hooks, fm_forward::FM_SET_MODEL, post, &args)
    }

    /// `FM_EmitSound`. True: nobody must hear the sound.
    pub fn forward_emit_sound(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        sound: &SoundCall<'_>,
        post: bool,
    ) -> bool {
        let args = [
            Arg::Cell(sound.ent.index.into()),
            Arg::Cell(sound.channel),
            Arg::text(sound.sample.as_bytes(), None),
            Arg::Cell(sound.volume.to_bits() as i32),
            Arg::Cell(sound.attenuation.to_bits() as i32),
            Arg::Cell(sound.flags),
            Arg::Cell(sound.pitch),
        ];
        self.forward_engine_call(eng, hooks, fm_forward::FM_EMIT_SOUND, post, &args)
    }

    /// `FM_ClientKill` and `client_kill`. True: the player stays alive.
    pub(crate) fn client_kill(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        id: i32,
    ) -> bool {
        let kill = fm_forward::FM_CLIENT_KILL;
        self.dispatch_fm_forward(eng, hooks, kill, false, &[id]) >= FMRES_SUPERCEDE
            || self.dispatch_forward_stop(eng, hooks, "client_kill", &[id]) >= PLUGIN_HANDLED
    }

    pub fn struct_forwards(&self) -> StructForwards {
        let has = |t: &[i32]| {
            self.state
                .fakemeta
                .forwards
                .iter()
                .any(|f| t.contains(&f.forward_type))
        };
        let public = |name: &str| {
            self.plugins
                .iter()
                .any(|p| p.is_running() && p.vm.find_public(name).is_some())
        };
        StructForwards {
            command: has(&[fm_forward::FM_CMD_START, fm_forward::FM_CMD_END])
                || !self.state.impulses.is_empty()
                || public("client_impulse")
                || public("client_cmdStart"),
            client_data: has(&[fm_forward::FM_UPDATE_CLIENT_DATA]),
            full_pack: has(&[fm_forward::FM_ADD_TO_FULL_PACK]),
        }
    }

    /// `FM_CmdStart`: plugins may change the command. True: the game must not see its start.
    pub fn forward_command(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
        cmd: &mut GoldSrcUserCmd,
        seed: u32,
        post: bool,
    ) -> bool {
        self.state.fakemeta.structs.command = Some(cmd.clone());
        let id = i32::from(slot) + 1;
        let args = [id, CURRENT, seed as i32];
        let res = self.dispatch_fm_forward(eng, hooks, fm_forward::FM_CMD_START, post, &args);
        let engine = !post && self.with_host(eng, hooks, |host, vm| host.engine_command(vm, id));
        if let Some(changed) = self.state.fakemeta.structs.command.take() {
            *cmd = changed;
        }
        engine || res >= FMRES_SUPERCEDE
    }

    /// `FM_UpdateClientData`. True: the game must not fill the data.
    pub fn forward_client_data(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        slot: u8,
        data: &mut GoldSrcClientData,
        post: bool,
    ) -> bool {
        let args = [i32::from(slot) + 1, i32::from(eng.client_lw(slot)), CURRENT];
        self.state.fakemeta.structs.client = Some(data.clone());
        let res =
            self.dispatch_fm_forward(eng, hooks, fm_forward::FM_UPDATE_CLIENT_DATA, post, &args);
        if let Some(changed) = self.state.fakemeta.structs.client.take() {
            *data = changed;
        }
        res >= FMRES_SUPERCEDE
    }

    /// `FM_GetGameDescription`: the name a plugin gives in the place of the game's.
    pub fn forward_game_description(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
    ) -> Option<String> {
        let forward = fm_forward::FM_GET_GAME_DESCRIPTION;
        let mut name = None;
        for (post, least) in [(false, FMRES_SUPERCEDE), (true, FMRES_OVERRIDE)] {
            self.state.fakemeta.forward_return_text = None;
            let res = self.dispatch_fm_forward(eng, hooks, forward, post, &[]);
            let given = self.state.fakemeta.forward_return_text.take();
            name = given.filter(|_| res >= least).or(name);
        }
        name
    }

    /// `FM_AddToFullPack`. `sent`: what the game answered (after it has run). `Some` is the
    /// plugins' answer in place of the game's.
    pub fn forward_full_pack(
        &mut self,
        eng: &mut EngineApi<'_>,
        hooks: &mut dyn AmxxCsHooks,
        ctx: &FullPackCtx<'_>,
        state: &mut GoldSrcEntityState,
        sent: Option<bool>,
    ) -> Option<bool> {
        let fm = &mut self.state.fakemeta;
        fm.structs.entity = Some(state.clone());
        fm.orig_retval = i32::from(sent.unwrap_or(false));
        fm.forward_return_val = None;
        let player = (1..=u16::from(eng.max_clients())).contains(&ctx.ent);
        let args = [
            CURRENT,
            i32::from(ctx.ent),
            i32::from(ctx.ent),
            i32::from(ctx.viewer) + 1,
            i32::from(ctx.hostflags),
            i32::from(player),
            0,
        ];
        let forward = fm_forward::FM_ADD_TO_FULL_PACK;
        let res = self.dispatch_fm_forward(eng, hooks, forward, sent.is_some(), &args);
        let fm = &mut self.state.fakemeta;
        if let Some(changed) = fm.structs.entity.take() {
            *state = changed;
        }
        let answer = fm.forward_return_val.take().is_some_and(|v| v != 0);
        let least = if sent.is_some() {
            FMRES_OVERRIDE
        } else {
            FMRES_SUPERCEDE
        };
        (res >= least).then_some(answer)
    }
}
