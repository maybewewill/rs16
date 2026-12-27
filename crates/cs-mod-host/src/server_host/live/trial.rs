//! A place where a plugin that is being loaded can try out what it declares: the real shop or prop
//! is made when a map starts, too late to tell the plugin what is wrong with it.

use cs_engine::{GameDll, Server, ServerConfig, ServerMap};
use cs_proto48::delta::{GoldSrcClientData, GoldSrcUserCmd};
use cs_proto48::usermsg::UserMsgRegistry;

use super::*;

/// An empty server without players and files, for the declarations of one plugin.
pub struct Trial {
    mod_id: String,
    core: Arc<Mutex<ServerModHostCore>>,
    server: Box<Server<Nothing>>,
}

/// Whose answer does not depend on what the map and the server have.
fn can_be_tried(name: &str) -> bool {
    let topics = [
        camera::FUNCTIONS,
        commands::FUNCTIONS,
        custom::FUNCTIONS,
        data::FUNCTIONS,
        modes::FUNCTIONS,
        past::FUNCTIONS,
        player_class::FUNCTIONS,
        props::FUNCTIONS,
        shop::FUNCTIONS,
        skins::FUNCTIONS,
        tasks::FUNCTIONS,
        zones::FUNCTIONS,
    ];
    let mut all = topics.into_iter().flatten();
    all.any(|f| f.0 == name && f.2 == Load)
}

impl Trial {
    pub fn new(mod_id: &str) -> Self {
        let config = ServerConfig {
            max_clients: 1,
            max_edicts: 32,
            ..ServerConfig::default()
        };
        let map = ServerMap::stub("trial");
        let (deltas, cvars) = Default::default();
        let core = ServerModHost::new().core_arc();
        let mut inner = core.lock().unwrap_or_else(|e| e.into_inner());
        inner.classes.trial = true;
        inner.classes.set_loading(Some(mod_id));
        drop(inner);
        Self {
            mod_id: mod_id.to_string(),
            core,
            server: Server::new_boxed(config, map, Nothing, deltas, cvars),
        }
    }

    /// The error that the call would end with when the map starts, as far as it is known now.
    pub fn call(&mut self, name: &str, args: &[LiveValue]) -> Result<(), LiveError> {
        let Some(function) = function(name).filter(|_| can_be_tried(name)) else {
            return Ok(());
        };
        let memory = Arc::clone(&classes::lock(&self.core).entities);
        let (core, mod_id) = (&self.core, self.mod_id.as_str());
        let (answer, missed) = self.server.outside_frame(|_, eng| {
            let mut call = Call {
                core,
                mod_id,
                memory: &memory,
                game: None,
                eng,
                args,
                counted: "argument",
                touched: Touched::default(),
                work: Cell::new(0),
                missed: Cell::new(false),
            };
            ((function.3)(&mut call), call.missed.get())
        });
        match answer {
            // Without a game there may be another reason than on the map.
            Err(wrong @ LiveError::Value(_)) if !missed => Err(wrong),
            _ => Ok(()),
        }
    }
}

/// The game of that server.
struct Nothing;

impl GameDll for Nothing {
    fn usermsgs(&self) -> UserMsgRegistry {
        UserMsgRegistry::cs16_default()
    }
    fn server_activate(&mut self, _: &mut EngineApi<'_>) {}
    fn server_deactivate(&mut self, _: &mut EngineApi<'_>) {}
    fn spawn_entity(
        &mut self,
        _: &mut EngineApi<'_>,
        _: EdictId,
        _: &str,
        _: &[(String, String)],
    ) -> bool {
        true
    }
    fn client_connect(&mut self, _: &mut EngineApi<'_>, _: u8) -> Result<(), String> {
        Ok(())
    }
    fn client_put_in_server(&mut self, _: &mut EngineApi<'_>, _: u8) {}
    fn client_disconnect(&mut self, _: &mut EngineApi<'_>, _: u8) {}
    fn client_command(&mut self, _: &mut EngineApi<'_>, _: u8, _: &[String]) {}
    fn client_userinfo_changed(&mut self, _: &mut EngineApi<'_>, _: u8) {}
    fn run_usercmd(&mut self, _: &mut EngineApi<'_>, _: u8, _: &GoldSrcUserCmd, _: u32) {}
    fn update_client_data(&mut self, _: &mut EngineApi<'_>, _: u8) -> GoldSrcClientData {
        GoldSrcClientData::default()
    }
    fn start_frame(&mut self, _: &mut EngineApi<'_>, _: f32) {}
}
