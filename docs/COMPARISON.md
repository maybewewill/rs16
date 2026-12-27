# Comparison with the original

What was compared with Steam's Counter-Strike 1.6 (build 10210), how, and what came out. Every result here
is from a run of both games on the same PC in December 2026: Windows 11, RTX 5070 Laptop, 1280×800 in a
window, 4x MSAA, 16x anisotropic filtering, `hl.exe -noforcemparms`.

The recordings, films and packet captures are not in the repository, because they contain files of Valve.

The pictures were compared on December 26, speed and server load were measured on December 27, 2026, shortly before the release
1.0.1. Movement, keys, joining and the server were measured in the days before. The tests that belong to them ran
again on the release.

## Picture

Both games play the same recording and save the same moments as pictures, 20 a second. The difference is the
mean brightness difference of all pixels, on a scale from 0 to 255. 1 is not visible.

Each game was filmed twice. Sparks, blood, smoke, shells, rain, snow and the angle of the muzzle flash are
random, so two films of the same game differ too. A spot of 4×4 pixels where a game differs from its own
second film is left out. The last two columns show the result with these spots, and how much of the picture
they are.

Some wall tiles are also random at every start of the original. The rewrite was given the tiles of the
original's run for the films.

### All 25 original maps

A tour through each map.

| Map | Pictures | Median difference | Under 0.05 | Under 0.5 | Median with random parts | Random area |
|---|---:|---:|---:|---:|---:|---:|
| as_oilrig | 569 | 0.006 | 97 % | 99 % | 0.006 | 0.0 % |
| cs_747 | 565 | 0.004 | 98 % | 98 % | 0.004 | 4.2 % |
| cs_assault | 563 | 0.006 | 97 % | 99 % | 0.006 | 1.2 % |
| cs_backalley | 559 | 0.005 | 98 % | 99 % | 0.005 | 0.2 % |
| cs_estate | 569 | 0.004 | 97 % | 99 % | 0.004 | 0.1 % |
| cs_havana | 564 | 0.006 | 97 % | 99 % | 0.006 | 0.1 % |
| cs_italy | 570 | 0.008 | 97 % | 99 % | 0.008 | 2.7 % |
| cs_militia | 566 | 0.004 | 97 % | 99 % | 0.004 | 9.5 % |
| cs_office | 569 | 0.004 | 97 % | 99 % | 0.004 | 0.6 % |
| cs_siege | 561 | 0.007 | 97 % | 98 % | 0.007 | 0.5 % |
| de_airstrip | 561 | 0.014 | 98 % | 99 % | 0.015 | 6.7 % |
| de_aztec | 561 | 0.069 | 45 % | 69 % | 0.595 | 8.1 % |
| de_cbble | 564 | 0.011 | 95 % | 99 % | 0.012 | 13.9 % |
| de_chateau | 569 | 0.011 | 97 % | 99 % | 0.011 | 0.2 % |
| de_dust | 565 | 0.011 | 97 % | 99 % | 0.012 | 12.7 % |
| de_dust2 | 562 | 0.007 | 96 % | 99 % | 0.008 | 12.7 % |
| de_inferno | 566 | 0.008 | 97 % | 99 % | 0.008 | 0.1 % |
| de_nuke | 560 | 0.005 | 99 % | 99 % | 0.005 | 2.4 % |
| de_piranesi | 564 | 0.010 | 98 % | 99 % | 0.010 | 0.1 % |
| de_prodigy | 570 | 0.005 | 95 % | 98 % | 0.005 | 0.4 % |
| de_storm | 564 | 0.007 | 97 % | 99 % | 0.007 | 0.1 % |
| de_survivor | 563 | 0.006 | 97 % | 99 % | 0.006 | 0.2 % |
| de_torn | 565 | 0.010 | 97 % | 99 % | 0.010 | 0.1 % |
| de_train | 564 | 0.007 | 97 % | 99 % | 0.007 | 0.1 % |
| de_vertigo | 566 | 0.008 | 96 % | 99 % | 0.008 | 0.0 % |

de_aztec has rain and de_survivor has snow. Both fall at random over the whole picture.

### Scenes

| Scene | Pictures | Median difference | Under 0.05 | Under 0.5 | Median with random parts | Random area |
|---|---:|---:|---:|---:|---:|---:|
| Bomb planted and exploding | 430 | 0.013 | 87 % | 91 % | 0.020 | 9.3 % |
| Doors with bullet marks | 444 | 0.004 | 93 % | 99 % | 0.004 | 21.7 % |
| Oil rig lift | 474 | 0.004 | 95 % | 99 % | 0.004 | 0.0 % |
| Falling | 304 | 0.009 | 91 % | 99 % | 0.009 | 6.4 % |
| Night vision | 344 | 0.162 | 22 % | 87 % | 0.164 | 0.1 % |
| Death | 468 | 0.009 | 94 % | 99 % | 0.013 | 20.4 % |
| Ladder | 390 | 0.004 | 94 % | 99 % | 0.004 | 0.0 % |
| cs_siege lift | 305 | 0.004 | 97 % | 99 % | 0.004 | 0.4 % |
| Flashlight | 369 | 0.003 | 89 % | 98 % | 0.003 | 0.7 % |
| Team-mates | 268 | 0.006 | 90 % | 98 % | 0.006 | 0.1 % |
| Sky, de_dust2 | 127 | 0.006 | 88 % | 97 % | 0.007 | 11.7 % |
| Sky, cs_estate | 122 | 0.006 | 91 % | 97 % | 0.006 | 0.0 % |
| Garage door | 482 | 0.004 | 97 % | 99 % | 0.004 | 0.5 % |
| Swimming | 404 | 0.004 | 94 % | 99 % | 0.004 | 0.4 % |
| Another player shooting | 544 | 0.007 | 95 % | 99 % | 0.010 | 0.0 % |
| Breaking glass | 348 | 0.008 | 82 % | 85 % | 0.513 | 5.3 % |
| Hostage, shots at it | 365 | 0.008 | 88 % | 96 % | 0.015 | 1.6 % |
| Players turning on the spot | 548 | 0.007 | 95 % | 99 % | 0.007 | 10.6 % |
| HE grenade, flashbang, smoke grenade | 485 | 0.007 | 96 % | 99 % | 0.040 | 19.9 % |
| Glock, USP, P228, Deagle | 520 | 0.005 | 95 % | 97 % | 0.007 | 22.9 % |
| Dual Elites, Five-SeveN, knife | 381 | 0.007 | 93 % | 98 % | 0.007 | 32.2 % |
| AK-47, M4A1, FAMAS | 483 | 0.007 | 97 % | 98 % | 0.008 | 15.1 % |
| Galil, SG-552, AUG, P90 | 545 | 0.007 | 85 % | 94 % | 0.007 | 24.8 % |
| M3, XM1014 | 349 | 0.006 | 77 % | 87 % | 0.015 | 0.3 % |
| MP5, TMP, MAC-10, UMP45 | 488 | 0.007 | 90 % | 96 % | 0.008 | 0.1 % |
| Four smoke clouds at once | 483 | 2.812 | 22 % | 25 % | 2.812 | 0.0 % |
| AWP, Scout | 368 | 0.006 | 77 % | 99 % | 0.007 | 7.4 % |
| G3SG1, SG-550, M249 | 505 | 0.006 | 80 % | 96 % | 0.007 | 8.2 % |
| Flight through walls | 566 | 0.005 | 96 % | 99 % | 0.007 | 9.2 % |

Clouds of several smoke grenades take a random shape, so these pictures cannot match one by one. Growth, size,
colour and duration of a cloud were compared on their own and are equal.

## Movement and view

The original recorded 39 games. Our prediction got the same commands and had to come to the same result.

| Value | Equal |
|---|---:|
| Speed, view height, recoil, on ground, in water | 95,805 of 95,805 frames |
| Position while alive | 93,631 of 93,631 frames |
| View angles while alive | 93,631 of 93,631 frames |
| Sounds, animations and events of own shots | 1,810 of 1,810 calls |
| Camera, 22 maps | about 61,000 of 61,000 frames |

### Jumps at different frame rates

Both games ran their own server on the same flat place of cs_747, with the same keys pressed by the same script. The
straight jump is a run of at least 1.1 seconds with a jump. The strafe jump adds `+moveleft` and `+left` with `cl_yawspeed 120` for the
first 0.3 seconds in the air. Three to six jumps of each kind at each setting; lengths in units, from the last moment on the
ground to the first.

| Frames a second | Straight, original | Straight, ReStrike | Strafe, original | Strafe, ReStrike |
|---:|---:|---:|---:|---:|
| 30 | 172.00 to 172.25 | 167.50 | 176.33 to 176.92 | 173.87 |
| 60 | 169.25 to 169.50 | 167.50 | 175.28 to 175.58 | 173.87 |
| 100 | 166.75 to 167.25 | 167.50 | 172.84 to 173.88 | 173.81 to 173.87 |
| 250 | 166.25 to 166.50 | 167.50 | 172.71 to 173.23 | 173.87 |
| 1000 in the original, no limit in ReStrike (2,100 to 2,600) | 166.00 | 167.50 | 172.84 to 172.95 | 173.87 |
| Vertical synchronisation (260) | not measured | 167.50 | not measured | 173.87 |

A jump of ReStrike always has 67 steps of 10 ms. At 100 frames a second the original is in the air for 67 frames too, but its
frames are a little shorter or longer than 10 ms, so its jumps differ by up to half a unit from each other.

While the player runs, no picture is more than a quarter of a unit off an even line, at any of these rates.

A key counts from the picture it arrives in, as in the original, so the moment of a jump is as exact as your frame rate.
The frame rate no longer changes what the jump does.

## Keys and mouse

Real key presses and clicks in both games, and the commands each one sent to the server.

| Test | Equal |
|---|---:|
| Walking, jumping, ducking, shooting | 76 of 76 stretches |
| Keys held while menus, chat and console open and close | 82 of 82 stretches |
| Quick buying with F1 and F2 | 215 of 215 server messages |
| Leaving the window and coming back | equal, except the case below |

Different: a mouse button pressed in another program and carried into the game costs the next click in the
original, not here.

## Server

The same scripted players on `hlds.exe` and on `cs-server`.

| Test | Equal |
|---|---:|
| 76 scripted games: walking, every weapon, wounds, grenades, bomb, hostages, VIP, money, rounds; 118,872 moments of the same tick on both sides | position, speed, health, ammunition, weapon timers and messages equal, except what the original itself does differently every time: spread of shots, sounds of steps and deaths, sparks, where a body falls, where a player starts |
| Doors, lifts and buttons, also over a new round | 338 of 339 events |
| What a joining player is told of the 25 original maps | 4,439 of 4,439 objects and the same files; only the pose of waiting hostages is random in both |
| Nine maps left alone for a minute | all map objects and ambient sounds |
| Messages while joining | same order and content |
| Join data in packets | 96 of 96 and 104 of 104 pieces |
| Time between updates when a player asks for 20, 30, 60 or 100 a second | same number of server frames: 5, 4, 2, 1 |
| Crate pushed, pulled and jumped on (the original's commands replayed in our server) | 37 of 37 updates |
| Thrown grenades: flight, bounces and the rhythm of their tumbling | equal; the tumbling was missing until this comparison |
| Server log of a whole session with one player | 47 of 47 lines in the same order, apart from names, times and our own settings |
| Notices to players about changed server settings | 26 of 26 |
| Speakers of a test map, heard at eight places | equal |

With 31 bots and one original client, `cs-server` kept 100 frames a second and the client lost no packet (45 seconds of de_dust2).

## Voice

Our client talked to the original through the original's server. It decoded all 285 packets and played
5.98 s of sound. The other direction was not tested live, because the original always records the real
microphone.

## Console, menus and plugins

| Test | Result |
|---|---|
| 414 lines typed into the client's console: commands, settings, wrong input | 366 answers equal to the letter |
| 161 lines sent to the server's console and over rcon | 124 answers equal to the letter |
| Console window, player list, message, team, class, buy and help windows, spectator menu, scoreboard, `net_graph`, game menu | photographed at the same step in both games and laid over each other |
| Our plugins (Retakes, 1v1 arenas, GunGame, deathmatch, zombie plague, VIP, statistics) on our server | menus, texts and effects seen in the original client |
| AMX Mod X 1.10 (build 5484) | 25 of its 26 plugins run, all of its 929 functions exist |

The other answers differ on purpose: names and versions of this project, settings of features the original does
not have, and passwords, which are not shown here.

## Speed

### Frame rate limit

Window in front, no vertical synchronisation, four seconds for each setting. ReStrike follows these rules of the
original with `cl_cmd_100hz 0`. By default its movement does not depend on the frame rate, and `fps_max 100` with
`fps_override 0` is no limit in the game.

| `fps_max` | Original | ReStrike |
|---:|---:|---:|
| 100 | 99.7 and 100.2 | 100.5 and 100.5 |
| 72 | 72.2 | 72.4 |
| 60 | 60.3 | 60.2 |
| 30 | 30.4 | 30.5 |
| 250 | 100.2 | 100.5 |

### Recordings played as fast as possible

Every run of the table in the README, which shows the middle values of them. Each number is the mean of
pictures per second over the same stretch of the recording. Both games had the focus, nothing was being
built or tested beside them, and they took turns. Other programs on the PC
slowed the original's first runs of Pistols, Grenades and Bomb; they are left in, and the README counts the
middle values.

| Recording | Original, runs 1 to 4 | ReStrike, runs 1 to 4 |
|---|---|---|
| de_dust2 | 2396, 2327, 2371, 2314 | 3466, 3671, 3647, 3655 |
| de_aztec, rain | 1904, 1864, 1950, 1811 | 2865, 3049, 3020, 3129 |
| de_inferno | 2174, 2287, 2340, 2257 | 3325, 3358, 3347, 3314 |
| Rifles | 1697, 1716, 1864, 1796 | 3189, 3193, 3266, 3238 |
| Pistols | 1618, 2059, 2055, 2027 | 3380, 3239, 3401, 3428 |
| Grenades | 1666, 1953, 2018, 1979 | 3341, 3308, 3388, 3365 |
| Bomb | 1643, 2155, 2136, 2113 | 3507, 3309, 3369, 3466 |

The run through de_dust2 in the film, 4 runs each: 1396 in the original, 2537 in ReStrike (+82 %).

Measured in a window with NVIDIA's driver only. Real full screen, other cards and other drivers were not
measured.

## Joining and server load

| | Original | ReStrike |
|---|---:|---:|
| Client: from the command to the game | 1.56 s | 1.30 s |
| Server: start until it answers | 322 ms | 224 ms |
| Server: memory, empty / 10 players | 98 / 311 MB | 74 / 80 MB |
| Server: one processor core at 100 frames a second, empty / 10 players | 4.3 / 7.0 % | 1.5 / 4.7 % |
| Server: the same at 1000 frames a second | 5.8 / 8.4 % | 6.2 / 11.3 % |
| Server: frames really made of 100 / 1000 | 91 to 100 / 564 to 662 | 100 / 995 to 997 |

de_dust2, 32 slots, ten walking players sent by a test program, middle value of three runs.

## Bots

Steam's Counter-Strike 1.6 has no bots, so this compares our two kinds with each other: the bots that play as a team
(the default) against the simpler ones that `bot_brain 0` brings back. All 25 original maps, 40 rounds each, five against
five, sides swapped halfway, the same level on both sides.

| Level | Rounds won by the team bots | Weakest map | Time stuck, team / simple | Seconds until an enemy is dead, team / simple |
|---|---:|---|---:|---:|
| Easy | 83 % | de_chateau, 68 % | 0.6 / 23 % | 1.2 / 1.2 |
| Normal | 71 % | cs_militia, 56 % | 0.7 / 16 % | 0.9 / 0.9 |
| Hard | 75 % | de_chateau, 54 % | 0.8 / 16 % | 1.0 / 0.8 |
| Expert | 94 % | de_chateau, 78 % | 0.7 / 16 % | 0.7 / 0.8 |

The last column is one bot with a rifle against somebody who strafes in the open, average of 150, 400 and 800 units, for each
the middle of 27 to 45 deaths. A difference of 0.1 or 0.2 s there means nothing.

## Not compared

- Other graphics cards and drivers than the one above.
- Real full screen: the original always takes the first display.
- Bots: Steam's Counter-Strike 1.6 has none.
- Online play with VAC. All tests ran on local servers with `-insecure`.
- Models, menus and plugins of other mods.
