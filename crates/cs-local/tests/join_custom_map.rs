//! A player who has only the game joins a map whose list names files, over the net's messages.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use cs_assets::bsp::BspMap;
use cs_assets::demo_pack::build_instant_demo_pack;
use cs_assets::test_maps;
use cs_clientcore::resources::ResourceFiles;
use cs_clientcore::{ConnState, Connection, ConnectionConfig};
use cs_engine::ServerMap;
use cs_local::{LocalGame, LocalOptions};
use cs_proto48::crypto::{md5_digest, md5_hex};
use cs_transport::{ChannelTransport, PeerAddr};
use cs_vfs::{Vfs, VfsConfig};

type Fetched = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// The files of a player with the whole game but for some names, and what they fetched.
struct PlayersFiles {
    game: Vfs,
    lacks: Vec<String>,
    fetched: Fetched,
}

impl ResourceFiles for PlayersFiles {
    fn exists(&self, path: &str) -> bool {
        !self.lacks.iter().any(|p| p == path) || self.fetched.lock().unwrap().contains_key(path)
    }

    fn md5(&self, path: &str) -> Option<[u8; 16]> {
        self.read(path).map(|bytes| md5_digest(&bytes))
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let fetched = self.fetched.lock().unwrap().get(path).cloned();
        fetched.or_else(|| self.game.read_bytes(path).ok())
    }

    fn studio_bounds(&self, path: &str) -> Option<([f32; 3], [f32; 3])> {
        cs_assets::mdl::studio_bounds(&self.read(path)?)
    }

    fn store(&mut self, path: &str, bytes: &[u8]) -> bool {
        let mut fetched = self.fetched.lock().unwrap();
        fetched.insert(path.to_string(), bytes.to_vec()).is_none()
    }
}

fn game_and(more: &[(&str, &[u8])]) -> Vfs {
    let mut files = build_instant_demo_pack().layered_entries();
    files.extend(
        more.iter()
            .map(|(name, bytes)| (name.to_string(), bytes.to_vec())),
    );
    Vfs::from_layered_memory(files, VfsConfig::default())
}

/// A player who `lacks` files joins the map kz_list of a server with `more` files, whose list
/// names `list`. Returns what they fetched, their console and the seconds it took.
fn join(
    list: &[&str],
    lacks: &[&str],
    more: &[(&str, &[u8])],
) -> (BTreeMap<String, Vec<u8>>, Vec<String>, f64) {
    let raw = test_maps::kz_tower().compile();
    let list = list.join("\r\n");
    let mut files: Vec<(&str, &[u8])> = vec![
        ("cstrike/maps/kz_list.bsp", &raw),
        ("cstrike/maps/kz_list.res", list.as_bytes()),
    ];
    files.extend(more);
    let server = game_and(&files);
    let map = BspMap::parse("kz_list", &raw, &server).expect("a map that loads");
    let map = ServerMap::from_bsp("kz_list", &raw, Arc::new(map)).expect("a map with a header");
    let options = LocalOptions {
        max_clients: 4,
        bots: 0,
        text_menus: true,
        ..LocalOptions::repeatable()
    };
    let mut local = LocalGame::start_with_map(map, Some(server.clone()), &options).expect("a game");

    let (net, player) = ChannelTransport::new_pair(PeerAddr::Web(0));
    let who = ConnectionConfig::new("Guest", 76_561_197_960_265_900, &md5_hex(b"guest"));
    let mut guest = Connection::new(net, PeerAddr::Web(0), who);
    let fetched = Fetched::default();
    guest.set_files(Box::new(PlayersFiles {
        game: game_and(&[]),
        lacks: lacks.iter().map(|name| name.to_string()).collect(),
        fetched: fetched.clone(),
    }));
    guest.connect();
    let start = local.time();
    for _ in 0..40_000 {
        guest.pump(local.time());
        for packet in player.drain_outbound() {
            assert!(local.push_p2p_packet(1, packet));
        }
        local.step();
        for (_, packet) in local.drain_p2p_packets() {
            let _ = player.push_inbound(packet);
        }
        if matches!(
            guest.state(),
            ConnState::InGame | ConnState::Disconnected(_)
        ) {
            break;
        }
    }
    let console = guest.take_console_lines();
    assert_eq!(guest.state(), &ConnState::InGame, "{console:?}");
    let fetched = std::mem::take(&mut *fetched.lock().unwrap());
    (fetched, console, local.time() - start)
}

#[test]
fn a_player_without_the_files_of_the_list_gets_what_there_is_and_plays() {
    let list = [
        "kz_gone.wad",
        "overviews/kz_list.txt",
        "sound/kz/here.wav",
        "readme/kz.html",
    ];
    let here: (&str, &[u8]) = ("cstrike/sound/kz/here.wav", b"RIFF and so on");
    let (fetched, console, _) = join(&list, &list, &[here]);
    assert!(fetched.into_keys().eq(["sound/kz/here.wav"]));
    let told: Vec<_> = console
        .iter()
        .filter(|line| line.contains("of this map missing"))
        .collect();
    assert_eq!(told.len(), 1, "{console:?}");
    assert!(told[0].starts_with("3 files"), "{told:?}");
    for name in ["kz_gone.wad", "overviews/kz_list.txt", "readme/kz.html"] {
        assert!(told[0].contains(name), "{told:?}");
    }
}

/// The map itself, which its list names again, a file longer than what a server lets pile up of
/// messages, and one that takes longer than a sign-on may stand still.
#[test]
fn a_player_without_the_map_gets_it_however_long_it_takes() {
    let mut x = 1u32;
    let mut noise = |len: usize| -> Vec<u8> {
        std::iter::repeat_with(|| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .take(len)
        .collect()
    };
    let (wad, tga) = (noise(300_000), noise(4_500_000));
    let list = ["maps/kz_list.bsp", "kz.wad", "gfx/env/kzup.tga"];
    let more: [(&str, &[u8]); 2] = [("cstrike/kz.wad", &wad), ("cstrike/gfx/env/kzup.tga", &tga)];
    let (fetched, console, secs) = join(&list, &list, &more);
    assert!(secs > 120.0, "{secs}");
    assert_eq!(fetched.len(), 3, "{console:?}");
    assert_eq!(fetched["maps/kz_list.bsp"], test_maps::kz_tower().compile());
    assert!(fetched["kz.wad"] == wad && fetched["gfx/env/kzup.tga"] == tga);
}
