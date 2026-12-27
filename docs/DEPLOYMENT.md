# Deploying `rs16`

> No Valve assets are bundled with `rs16` or its Docker image. Mount your Half-Life / CS 1.6 directory read-only.

## 1. Single-Binary `cs-server`

`--features mod-py` adds the Python plugins; the downloads and the Docker image have them. Without `--plugins-toml`, `--mods-dir` or `--amxx-dir` (or a `cstrike/configs/plugins.toml` in the game folder) the server loads no plugin and plays like the original.

```bash
cargo build --release -p cs-server --features mod-py --bin cs-server
./target/release/cs-server \
  --proto48 \
  --gamedir /path/to/Half-Life \
  --port 27015 \
  --web-port 27016 \
  --web-dir ./dist/web \
  --map de_dust2 \
  --maxplayers 16 \
  --bots 4 \
  --admin \
  +rcon_password your-strong-secret
```

### `cs-server` CLI Flags

| Flag / Alias | Value | Description |
|---|---|---|
| `--help` / `-h` | _(switch)_ | Prints the most important options and exits. |
| `--proto48` / `-console` | _(switch)_ | Protocol 48 dedicated server mode (HLDS-compatible no-op). |
| `--gamedir` / `-g` | `<path>` | Half-Life root containing `cstrike/` and `valve/` (or `CS16_GAMEDIR`). |
| `-game` | `<mod>` | Mod subdir under `--gamedir` (default `cstrike`). |
| `--map` / `-m` / `+map` | `<name>` | Starting map (default `de_dust2`). |
| `--ip` / `-ip` / `+ip` | `<addr>` | Bind address (default `0.0.0.0`). |
| `--port` / `-p` / `-port` / `+port` | `<u16>` | UDP Protocol 48 game, A2S, and RCON port (default `27015`). |
| `--maxplayers` / `-maxplayers` / `+maxplayers` | `1..32` | Max player slots. |
| `--hostname` / `+hostname` | `<name>` | Server hostname. |
| `--bots` / `-b` | `0..32` | Initial ZBot count (`bot_quota`). |
| `--sys-ticrate` / `-sys_ticrate` / `+sys_ticrate` | `<hz>` | Server tick rate (`sys_ticrate`). |
| `-pingboost` | `0..3` | HLDS-compatible frame pacing (`0..=3`). |
| `--web-port` | `<u16>` | TCP port for `/ws`, static files, `/servers`, `/api/server-info`, `/docs/`, `/mods/`, `/playground/`. The web admin needs `--admin`, too. |
| `--web-dir` | `<dir>` | Static directory served on `--web-port` (e.g. `dist/web`). |
| `--embed-web` | _(switch)_ | Serve compiled-in web UI without `--web-dir`. |
| `--webtransport-port` | `<u16>` | UDP port for HTTP/3 WebTransport datagrams alongside `--web-port`. |
| `--wt-cert` / `--wt-key` | `<pem>` | TLS cert/key PEM pair for `--webtransport-port` (omitted → ephemeral 13-day ECDSA P-256 cert). |
| `--admin` | _(switch)_ | Enable `/admin` UI and authenticated `/api/*` endpoints, which are 404 without it. Uses port 27016 if `--web-port` is not given. **Whoever knows the rcon password can then change and load plugins.** |
| `--replay-rounds` | `<usize>` | Round `.dem` replay ring buffer capacity (default `32`; `0` disables). |
| `--mods-dir` | `<dir>` | Load every WASM (`.wasm`/`.csmod`) and Python (`.py`) mod of a directory. |
| `--amxx-dir` | `<dir>` | Load `.amxx` plugins from directory (incompatible with `--walk-game`). |
| `--plugins-toml` | `<file>` | Load plugins and paths from a manifest (e.g. `configs/plugins.toml`). |
| `--check-maps` | `<file or folder>...` | Loads and plays each map without a network, says in plain sentences what is wrong with it, and exits. |
| `--import-amxx` | `<dir>` | Import `addons/amxmodx` into `rs16` configs and exit. |
| `--out-dir` | `<dir>` | Output directory for `--import-amxx`. |
| `--master` | `<ip:port>` | Master server heartbeat target (repeatable). |
| `-nomaster` | _(switch)_ | Disable master server registration. |
| `-pyconsole` | _(switch)_ | `py <line>` on the server's own console runs Python inside the server ([how](MODDING-TOOLS.md#python-on-the-server-console)). Needs `--features mod-py`. |
| `-pyconsole_rcon` | _(switch)_ | The same with the rcon password, over the network and in the web panel. Needs `-pyconsole`. **Whoever knows the rcon password then controls the server.** |
| `-insecure` | _(switch)_ | Advertise non-VAC/insecure in `A2S_INFO`. |
| `--relay-allow` | `<ip:port>` | Allowlisted UDP target for `/relay` WS-to-UDP bridge (repeatable; needs `--web-port`). |
| `--relay-no-rcon` | _(switch)_ | Block RCON OOB packets on `/relay`. |
| `--walk-game` | _(switch)_ | Minimal walk-only engine test mode. |
| `+<cvar> <value>` | `<val>` | Set initial CVar at startup (e.g. `+rcon_password secret +mp_freezetime 0`). |

### Settings for Each Kind of Map

`sv_map_kind_cfg 1` in `server.cfg` (or `listenserver.cfg`) runs `configs/maps/<kind>.cfg` whenever a map starts. The kind is what stands before the first `_` of the name: `kz.cfg` for `kz_tower`. With the next map every cvar that the file changed has its old value again, unless somebody changed it meanwhile. It is `0` by default, and then no such file is read.

- There are files for `kz` (also `bkz`), `surf`, `bhop`, `deathrun` (`dr`), `hns`, `jail` (`jb`, `ba`), `aim`, `awp`, `fy`, `he`, `35hp` (`ka`), `zm` and `ze`. For another kind add a file with its name.
- The order is: the settings of the server, the file of the kind, `maps/<map>_load.cfg` of the one map.
- The server looks in `cstrike/configs/maps`, then in `configs/maps` of the folder it runs in, then takes the files that are in the program.
- Plugins for some kinds only: `maps = ["kz", "bhop"]` under `[[plugins]]` in `configs/plugins.toml` loads the plugin on such maps and unloads it on others. `mods/gamemodes/timer.py` is there this way, switched off: a clock for runs with the best times of each map. A package that brings files for the players (`assets`) has to be loaded on all maps.

### Checking Maps Before Players Do

```bash
cs-server --check-maps cstrike/maps/kz_tower.bsp        # or a folder with maps
```

Each map is loaded and played by bots for half a minute, in a process of its own, so that one that breaks the server breaks only the check. The report says in plain sentences what is missing or wrong. The exit code is 0 when every map can be played.

### Maps Made by Players

Put the files of the map into the `cstrike` folder of the server: `maps/<map>.bsp`, its list `maps/<map>.res` if it came with one, and its wads, models and sounds. Check it with `--check-maps`, which also names the files that are missing or too large to be sent.

- Players without the map get it when they join, also those with the original game: the map, the models and sounds it uses, and the files that `maps/<map>.res` names, except programs and `.cfg` files. A wad that no list names is not sent: write its name into the `.res` file, one file per line.
- The files come through the game's own connection, 15 to 25 KB a second at the usual `rate` of 30000. A small map is there in half a minute, one of 6 MB takes two to three.
- The server sends no file that is larger than `sv_filetransfermaxsize` (10485760 bytes), and none above 64 MB, whatever the value.
- For large maps set `sv_downloadurl "http://example.com/cstrike/"` in `server.cfg`: a web server with the same folders (`maps/`, `models/`, `sound/`). Players fetch the files there, and what it does not have comes from the game server.
- With `sv_allowdownload 0` the server itself sends no files.

---

## 2. Docker & Docker Compose

`Dockerfile` builds `cs-server` and the `cs-web` WASM bundle in a multi-stage `--locked` Rust build and runs as unprivileged user `cs16` on `debian:bookworm-slim`. It starts with the plugins of `configs/plugins.toml`; leave out `--plugins-toml` for the original game.

```bash
# Docker Compose
export CS16_GAMEDIR=/srv/steam/Half-Life
export CS16_MAP=de_dust2
export CS16_MAXPLAYERS=16
export CS16_HOSTNAME="My CS 1.6 Server"
docker compose up -d --build
```

```bash
# Direct docker run
docker build -t rs16/cs-server:latest .
docker run -d --name cs16-server \
  -p 27015:27015/udp -p 27016:27016/tcp \
  -v /srv/steam/Half-Life:/gamedir:ro \
  rs16/cs-server:latest \
  --proto48 --gamedir /gamedir --port 27015 --web-port 27016 --web-dir /app/web --map de_dust2
```

Ports: `27015/udp` (Protocol 48, A2S, RCON), `27016/tcp` (Web client, `/ws`, with `--admin` also the web admin), optional `27017/udp` (HTTP/3 WebTransport).

The image and `docker-compose.yml` start without the web admin. To have it, add `--admin` and an rcon password. With `docker run`, write them after the other options: `... --map de_dust2 --admin +rcon_password your-strong-secret`. With Docker Compose, add three lines at the end of `command:` in `docker-compose.yml`:

```yaml
      - "--admin"
      - "+rcon_password"
      - "your-strong-secret"
```

---

## 3. Web Admin (`/admin`) & HTTP API

Enable with `--admin` and set `rcon_password`; without a password every protected route answers 401. **With `--admin`, whoever knows the rcon password can change and load plugins.** Protected `/api/*` routes require `Authorization: Bearer <rcon_password>` or `X-Admin-Token` (constant-time check). `/api/server-info` is public and there without `--admin`.

| Endpoint | Method | Purpose |
|---|---|---|
| `/admin` | GET | Web Admin UI (players, bots, map switcher, RCON, leaderboard, 2D replays, ResMon) |
| `/api/server-info` | GET | Public WebSocket / WebTransport port and `serverCertificateHashes` |
| `/api/status` | GET | Server status and map list |
| `/api/players` | GET | Connected human players and ZBots |
| `/api/stats` | GET | Match leaderboard (K/D, HS%, ADR, assists, plants/defuses, MVPs) |
| `/api/replays` | GET | Recorded HLDEMO v5 round index (ring buffer: 32 rounds / 128 MiB cap) |
| `/api/replays/<id>.dem` | GET | Download standard `.dem` playable via `viewdemo` / `playdemo` |
| `/api/replays/<id>/timeline` | GET | 2D round replay timeline JSON |
| `/api/map-overview/<map>[.png]` | GET | Tactical map overview metadata and PNG |
| `/api/rcon` | POST | Execute `{"command":"..."}` (max 1024 bytes) |
| `/api/invite` | GET | Generate `?join=<host:port>&room=<code>` invite link |
| `/api/mods` | GET | Loaded WASM/Python/AMXX plugins and ResMon CPU metrics |
| `/api/mods/<id>/toggle` | POST | Pause or resume a plugin live |
| `/api/mods/faults[/<file>]` | GET | Black-box `ModFaultDump` index and JSON download |
| `/api/mods/source/<path>` | GET / PUT | Read or syntax-check + hot-reload sandboxed `.py` plugin source |
| `/docs/`, `/mods/`, `/playground/` | GET | Static docs portal, plugin hub, and browser Python playground |

---

## 4. `cs-master` & WebRTC Signaling

```bash
cargo build --release -p cs-master --bin cs-master
./target/release/cs-master \
  --udp 0.0.0.0:27010 \
  --http 0.0.0.0:27080 \
  --allow-origin https://play.example.com
```

- `--allow-origin <origin>` (repeatable, default: none): CORS allowlist for `/servers`, `/lobbies`, `/lobbies/<room>/signal`. Wildcard `*` is disabled.
- Servers register with `--master <ip:port>`. Players see them on the page `Internet` of the server browser after `cl_masterserver "play.example.com:27010"` in the console.
- `POST /lobbies` issues a per-room `signal_token` passed in `#signal_token=<token>` and authenticated via `X-Lobby-Token`.
- Native join: `connect play.example.com:27015`. Browser invite: `https://play.example.com/?join=play.example.com%3A27016&room=dust-01`.

---

## 5. Asset & Config Paths

| Platform | Config / Data | Steam Auto-Discovery |
|---|---|---|
| Linux (XDG) | `$XDG_CONFIG_HOME/rs16` · `$XDG_DATA_HOME/rs16` | `~/.local/share/Steam`, `~/.steam/*`, Flatpak Steam (`libraryfolders.vdf`) |
| Steam Deck | Same as Linux (auto-detected via `SteamDeck=1` / `gamescope` / SteamOS) | Above + `/run/media/mmcblk0p1/SteamLibrary/steamapps/common/Half-Life` |
| macOS | `~/Library/Application Support/rs16` | `~/Library/Application Support/Steam/steamapps/libraryfolders.vdf` |
| Windows | `%APPDATA%\rs16` | Registry / `libraryfolders.vdf` |

Override on any OS with `CS16_GAMEDIR=/path/to/Half-Life` or `--gamedir /path/to/Half-Life`.
