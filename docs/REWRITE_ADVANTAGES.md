# What the Rust version does differently inside

How it compares with the original as a game, and how fast it is, is in [COMPARISON.md](COMPARISON.md). This page is
about the inside.

## Safety

- No crate of the workspace may contain `unsafe` code (`unsafe_code = "forbid"` in `Cargo.toml`). That includes the
  readers of maps, models, sprites, recordings and navigation files, the network protocol, the interpreter for
  AMX Mod X plugins and the one for Python.
- `cl_filterstuffcmd` keeps servers from changing the settings and keys of a player, as in the original.
- The relay for browser players only talks to servers on its list and limits how much each player sends.
- The admin page compares the password in constant time and edits only files of the plugin and config folders.

## Client

- The picture is drawn with `wgpu` (Vulkan or Direct3D 12) and not with OpenGL. The light, fog, gamma and texture rules
  of the original are ported to it.
- The game and the drawing run on two threads.
- Models are bent on the graphics card, and all smoke sprites of a picture are one draw call.
- Ray tracing (`r_rtx`) and upscaling (`r_fsr`) are extra features of the build and off by default.

## Server

- One program file without DLLs. It contains the engine, the game, the bots, the web admin page and the plugin host.
- The updates of sixteen and more players are packed on several threads. The result does not depend on their number.
- Players come over UDP like in the original, or from the browser over WebSocket and WebTransport.

## Plugins

| | AMX Mod X with Metamod | ReStrike |
|---|---|---|
| Languages | Pawn, C++ as `.dll` or `.so` | Python, Rust, C++, Go, and compiled Pawn (`.amxx`) |
| To see a change | Compile, then change the map | Save the Python file |
| A plugin fails | A C++ module can take the server down | The plugin stops, the server goes on |
| Limits | None | Time and memory for every plugin |
| After a failure | Error log | The failing call is saved and can be played again with `cargo xtask mod replay` |
| Load per plugin | `amx_plugins` lists them | `mod_stats` and the admin page show the time of each |

Moving a server over: `cargo xtask import-amxx` takes admins, map lists, settings and texts of AMX Mod X. See
[MODDING.md](MODDING.md).
