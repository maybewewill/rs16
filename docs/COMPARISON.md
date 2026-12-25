# Comparison with the original

What was compared with Steam's Counter-Strike 1.6 (build 10210), how, and what came out. Every result here
is from a run of both games on the same PC in December 2026: Windows 11, RTX 5070 Laptop, 1280×800 in a
window, 4x MSAA, 16x anisotropic filtering, `hl.exe -noforcemparms`.

The recordings, films and packet captures are not in the repository, because they contain files of Valve.

The versions measured: pictures `c45486ab`, speed `340a5a22`, server load `4d47948f`, all shortly before the release
2.0.0. Movement, keys, joining and the server were measured in the days before. The tests that belong to them ran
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

### All 26 maps

A tour through each map.

| Map | Pictures | Median difference | Under 0.05 | Under 0.5 | Median with random parts | Random area |
|---|---:|---:|---:|---:|---:|---:|
| as_oilrig | 567 | 0.006 | 97 % | 99 % | 0.006 | 0.0 % |
| cs_747 | 566 | 0.004 | 98 % | 98 % | 0.004 | 0.3 % |
| cs_assault | 566 | 0.006 | 97 % | 99 % | 0.006 | 1.4 % |
| cs_backalley | 566 | 0.005 | 97 % | 99 % | 0.005 | 0.2 % |
| cs_estate | 565 | 0.004 | 97 % | 99 % | 0.004 | 0.1 % |
| cs_havana | 564 | 0.006 | 97 % | 99 % | 0.006 | 0.1 % |
| cs_italy | 569 | 0.008 | 97 % | 99 % | 0.008 | 3.2 % |
| cs_militia | 565 | 0.004 | 97 % | 99 % | 0.004 | 7.2 % |
| cs_office | 568 | 0.004 | 97 % | 99 % | 0.004 | 0.3 % |
| cs_siege | 562 | 0.007 | 97 % | 98 % | 0.007 | 0.5 % |
| de_airstrip | 562 | 0.014 | 98 % | 99 % | 0.014 | 5.1 % |
| de_aztec | 567 | 0.131 | 37 % | 71 % | 0.692 | 5.9 % |
| de_cbble | 559 | 0.011 | 95 % | 98 % | 0.012 | 8.6 % |
| de_chateau | 570 | 0.011 | 96 % | 99 % | 0.011 | 0.1 % |
| de_chekhov | 565 | 0.015 | 97 % | 99 % | 0.015 | 0.0 % |
| de_dust | 569 | 0.011 | 97 % | 99 % | 0.012 | 10.6 % |
| de_dust2 | 560 | 0.007 | 97 % | 99 % | 0.008 | 13.7 % |
| de_inferno | 570 | 0.008 | 97 % | 99 % | 0.008 | 0.1 % |
| de_nuke | 568 | 0.005 | 97 % | 99 % | 0.005 | 7.2 % |
| de_piranesi | 563 | 0.010 | 98 % | 99 % | 0.010 | 0.1 % |
| de_prodigy | 573 | 0.005 | 95 % | 98 % | 0.005 | 0.4 % |
| de_storm | 565 | 0.007 | 97 % | 99 % | 0.007 | 0.1 % |
| de_survivor | 564 | 0.006 | 97 % | 99 % | 0.006 | 0.1 % |
| de_torn | 565 | 0.010 | 97 % | 99 % | 0.010 | 0.1 % |
| de_train | 559 | 0.007 | 98 % | 99 % | 0.007 | 0.1 % |
| de_vertigo | 572 | 0.009 | 95 % | 99 % | 0.009 | 0.0 % |

de_aztec has rain and de_survivor has snow. Both fall at random over the whole picture.

### Scenes

| Scene | Pictures | Median difference | Under 0.05 | Under 0.5 | Median with random parts | Random area |
|---|---:|---:|---:|---:|---:|---:|
| Bomb planted and exploding | 427 | 0.017 | 79 % | 87 % | 0.020 | 13.0 % |
| Doors with bullet marks | 451 | 0.004 | 96 % | 99 % | 0.004 | 18.3 % |
| Oil rig lift | 465 | 0.004 | 97 % | 99 % | 0.004 | 0.0 % |
| Falling | 299 | 0.007 | 94 % | 98 % | 0.009 | 18.4 % |
| Night vision | 348 | 0.108 | 34 % | 87 % | 0.147 | 0.1 % |
| Death | 467 | 0.009 | 94 % | 99 % | 0.013 | 21.6 % |
| Ladder | 382 | 0.004 | 96 % | 99 % | 0.004 | 0.0 % |
| cs_siege lift | 305 | 0.004 | 97 % | 99 % | 0.004 | 0.1 % |
| Flashlight | 372 | 0.003 | 86 % | 98 % | 0.003 | 14.0 % |
| Team-mates | 265 | 0.006 | 91 % | 98 % | 0.006 | 0.1 % |
| Sky, de_dust2 | 127 | 0.006 | 88 % | 97 % | 0.007 | 20.4 % |
| Sky, cs_estate | 124 | 0.006 | 90 % | 97 % | 0.006 | 0.0 % |
| Garage door | 488 | 0.004 | 96 % | 99 % | 0.004 | 0.4 % |
| Swimming | 405 | 0.004 | 94 % | 99 % | 0.004 | 0.2 % |
| Another player shooting | 539 | 0.006 | 96 % | 99 % | 0.009 | 13.3 % |
| Breaking glass | 344 | 0.011 | 83 % | 86 % | 0.577 | 5.3 % |
| Hostage, shots at it | 365 | 0.008 | 93 % | 98 % | 0.012 | 1.6 % |
| Players turning on the spot | 545 | 0.006 | 95 % | 99 % | 0.007 | 9.1 % |
| HE grenade, flashbang, smoke grenade | 489 | 0.006 | 95 % | 99 % | 0.059 | 13.6 % |
| Glock, USP, P228, Deagle | 524 | 0.006 | 93 % | 97 % | 0.007 | 28.2 % |
| Dual Elites, Five-SeveN, knife | 389 | 0.007 | 92 % | 98 % | 0.007 | 11.8 % |
| AK-47, M4A1, FAMAS | 486 | 0.007 | 91 % | 97 % | 0.008 | 27.7 % |
| Galil, SG-552, AUG, P90 | 546 | 0.007 | 86 % | 93 % | 0.008 | 0.9 % |
| M3, XM1014 | 345 | 0.006 | 83 % | 92 % | 0.015 | 0.0 % |
| MP5, TMP, MAC-10, UMP45 | 481 | 0.006 | 92 % | 96 % | 0.008 | 29.8 % |
| Four smoke clouds at once | 485 | 3.926 | 22 % | 25 % | 3.926 | 3.8 % |
| AWP, Scout | 360 | 0.006 | 91 % | 93 % | 0.007 | 25.6 % |
| G3SG1, SG-550, M249 | 505 | 0.007 | 79 % | 97 % | 0.007 | 2.3 % |
| Flight through walls | 561 | 0.005 | 98 % | 99 % | 0.007 | 17.8 % |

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
| Doors, lifts and buttons, also over a new round | 338 of 339 events |
| Nine maps left alone for a minute | all map objects and ambient sounds |
| Messages while joining | same order and content |
| Join data in packets | 96 of 96 and 104 of 104 pieces |
| Time between updates when a player asks for 20, 30, 60 or 100 a second | same number of server frames: 5, 4, 2, 1 |
| Crate pushed, pulled and jumped on (the original's commands replayed in our server) | 37 of 37 updates |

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
| AMX Mod X 1.10 (build 5484) | 25 of its 26 plugins run, 845 of its 929 functions exist |

The other answers differ on purpose: names and versions of this project, settings of features the original does
not have, and passwords, which are not shown here.

## Speed

Every run of the table in the README, which shows the middle values of them. Each number is the mean of
pictures per second over the same stretch of the recording. Both games had the focus, nothing was being
built or tested beside them, and they took turns. Something else on the PC disturbed single runs of both
games, for example the original's first one on de_aztec; they are left in. In two runs the original did
not start de_aztec and de_inferno, so those two were run again later in both games.

| Recording | Original, runs 1 to 4 | cs16-rs, runs 1 to 4 |
|---|---|---|
| de_dust2 | 2356, 2299, 2354, 2392 | 3821, 3717, 3421, 3950 |
| de_aztec, rain | 1322, 2018, 1913, 1620 | 3004, 3081, 3143, 2995 |
| de_inferno | 1925, 2208, 2159, 2105 | 3170, 3294, 3333, 3350 |
| Rifles | 1875, 1815, 1843, 1711 | 3273, 3337, 3363, 3404 |
| Pistols | 2082, 2022, 2096, 1891 | 3519, 3538, 3626, 3610 |
| Grenades | 1913, 1979, 1845, 1862 | 2948, 3392, 3415, 3414 |
| Bomb | 1427, 1731, 1762, 1775 | 2960, 3083, 3129, 3156 |

Measured in a window with NVIDIA's driver only. Real full screen, other cards and other drivers were not
measured.

## Joining and server load

| | Original | cs16-rs |
|---|---:|---:|
| Client: from the command to the game | 1.56 s | 1.30 s |
| Server: start until it answers | 332 ms | 191 ms |
| Server: memory, empty / 10 players | 98 / 311 MB | 73 / 78 MB |
| Server: one processor core at 100 frames a second, empty / 10 players | 4.3 / 7.0 % | 0.7 / 5.0 % |
| Server: the same at 1000 frames a second | 5.8 / 8.4 % | 6.5 / 11.1 % |
| Server: frames really made of 100 / 1000 | 91 to 100 / 564 to 662 | 100 / 995 to 998 |

de_dust2, 32 slots, ten walking players sent by a test program, middle value of three runs.

## Not compared

- Other graphics cards and drivers than the one above.
- Real full screen: the original always takes the first display.
- Bots: Steam's Counter-Strike 1.6 has none.
- Online play with VAC. All tests ran on local servers with `-insecure`.
- Models, menus and plugins of other mods.
