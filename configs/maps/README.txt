Settings by the kind of a map
=============================

The letters before the first "_" of a map's name say what kind of map it is: kz_tower is a
climbing map, surf_ski a surfing map. With

    sv_map_kind_cfg 1

in server.cfg the server runs the file with that name from this folder each time such a map
starts: kz.cfg for kz_tower, surf.cfg for surf_ski. When the next map comes, everything the file
changed goes back to what it was before. What you change by hand meanwhile stays.

It is off by default: a server without that line plays every map with its own settings, like the
original.

Order: this file, then maps/<map>_load.cfg of the one map. So a setting for one map goes there.

A new kind needs nothing but a new file here with its name. The files with only one line (dr.cfg,
jb.cfg ...) are kinds with two names.

The server looks for the file in cstrike/configs/maps first, then in configs/maps beside itself.
The files of this folder are in the program, too: without any file on the disk they still count.
