//! Breaks a map file on purpose: lengths, places and numbers that lie, text without an end. The
//! same number always breaks the same way.

const LUMPS: usize = 15;
const ENTITIES: usize = 0;
const TEXTURES: usize = 2;

/// Numbers that are at the edge of something.
const EDGES: [i32; 18] = [
    0,
    1,
    -1,
    2,
    -2,
    127,
    255,
    256,
    -32768,
    32767,
    65535,
    65536,
    0x0fff_ffff,
    0x4000_0000,
    i32::MAX,
    i32::MAX - 3,
    i32::MIN,
    i32::MIN + 1,
];

const FLOATS: [f32; 10] = [
    0.0,
    -0.0,
    f32::NAN,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::MAX,
    f32::MIN_POSITIVE,
    1e-20,
    4096.0,
    -1e9,
];

/// Things a text of entities can hold that a program does not wait for.
const TEXTS: [&str; 16] = [
    "{",
    "}",
    "\"",
    "\0",
    "{ \"classname\" ",
    "{\n\"classname\" \"func_door\"\n\"model\" \"*99999\"\n}\n",
    "{\n\"classname\" \"func_wall\"\n\"model\" \"*-1\"\n}\n",
    "{\n\"classname\" \"trigger_teleport\"\n\"target\" \"nowhere\"\n\"model\" \"*1\"\n}\n",
    "{\n\"classname\" \"multi_manager\"\n\"targetname\" \"m\"\n\"m\" \"0\"\n\"m#1\" \"0\"\n}\n",
    "{\n\"classname\" \"trigger_auto\"\n\"target\" \"m\"\n\"spawnflags\" \"4294967295\"\n}\n",
    "{\n\"classname\" \"func_train\"\n\"target\" \"p\"\n\"model\" \"*1\"\n\"speed\" \"1e38\"\n}\n\
     {\n\"classname\" \"path_corner\"\n\"targetname\" \"p\"\n\"target\" \"p\"\n\"origin\" \"nan inf 1e39\"\n}\n",
    "{\n\"classname\" \"info_player_start\"\n\"origin\" \"99999 -99999 99999\"\n}\n",
    "{\n\"classname\" \"light\"\n\"style\" \"-5\"\n\"targetname\" \"l\"\n\"pattern\" \"\"\n}\n",
    "{\n\"classname\" \"env_sprite\"\n\"model\" \"../../../x.spr\"\n\"scale\" \"nan\"\n}\n",
    "{\n\"classname\" \"ambient_generic\"\n\"message\" \"!\"\n\"health\" \"-1e9\"\n\"cspinup\" \"-1\"\n}\n",
    "{\n\"classname\" \"worldspawn\"\n\"wad\" \";;;../../x.wad;\\\\\\\\;\"\n\"skyname\" \"\"\n}\n",
];

struct Rng(u64);

impl Rng {
    /// `splitmix64`.
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Below `end`, 0 for none.
    fn below(&mut self, end: usize) -> usize {
        (self.next() % end.max(1) as u64) as usize
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

fn number(map: &[u8], at: usize) -> usize {
    let bytes = map.get(at..at + 4).and_then(|b| b.try_into().ok());
    bytes.map_or(0, |b| i32::from_le_bytes(b).max(0) as usize)
}

/// Where the lump is in the file, as far as it is in the file.
fn lump(map: &[u8], index: usize) -> std::ops::Range<usize> {
    let from = number(map, 4 + index * 8).min(map.len());
    let end = from.saturating_add(number(map, 8 + index * 8));
    from..end.min(map.len())
}

fn put(map: &mut [u8], at: usize, bytes: &[u8]) {
    if let Some(place) = map.get_mut(at..at + bytes.len()) {
        place.copy_from_slice(bytes);
    }
}

/// `text` as the lump `index`, at the end of the file.
fn replace_lump(map: &mut Vec<u8>, index: usize, lump: &[u8]) {
    let at = map.len() as i32;
    map.extend_from_slice(lump);
    put(map, 4 + index * 8, &at.to_le_bytes());
    put(map, 8 + index * 8, &(lump.len() as i32).to_le_bytes());
}

/// `map` with one to four faults, chosen by `seed`.
pub fn damage(map: &[u8], seed: u64) -> Vec<u8> {
    let mut map = map.to_vec();
    let rng = &mut Rng(seed);
    for _ in 0..=rng.below(4) {
        if map.len() < 4 + LUMPS * 8 {
            break;
        }
        match rng.below(12) {
            // The table of contents lies.
            0 | 1 => {
                let at = 4 + rng.below(LUMPS * 2) * 4;
                let near = number(&map, at) as i32;
                let end = map.len() as i32;
                let lie = match rng.below(4) {
                    0 => near.wrapping_add(rng.pick(&EDGES[..8])),
                    1 => end.wrapping_add(rng.pick(&EDGES[..5])),
                    2 => rng.below(map.len()) as i32,
                    _ => rng.pick(&EDGES),
                };
                put(&mut map, at, &lie.to_le_bytes());
            }
            // One number in a lump of numbers.
            2..=6 => {
                let place = lump(&map, 1 + rng.below(LUMPS - 1));
                for _ in 0..=rng.below(3) {
                    let at = place.start + rng.below(place.len()) / 2 * 2;
                    let edge = rng.pick(&EDGES);
                    match rng.below(3) {
                        0 => put(&mut map, at, &(edge as i16).to_le_bytes()),
                        1 => put(&mut map, at / 4 * 4, &edge.to_le_bytes()),
                        _ => put(&mut map, at / 4 * 4, &rng.pick(&FLOATS).to_le_bytes()),
                    }
                }
            }
            // The list of textures and the head of one: name, size, places of the pictures.
            7 => {
                let place = lump(&map, TEXTURES);
                let count = number(&map, place.start).min(place.len() / 4);
                let mut at = place.start + rng.below(count + 1) * 4;
                if rng.below(3) > 0 {
                    at = place.start + number(&map, at).min(place.len()) + rng.below(10) * 4;
                }
                put(&mut map, at, &rng.pick(&EDGES).to_le_bytes());
            }
            // The text of the entities.
            8 | 9 => {
                let mut text = map[lump(&map, ENTITIES)].to_vec();
                let at = rng.below(text.len() + 1);
                match rng.below(5) {
                    0 => text.truncate(at),
                    1 => {
                        let end = (at + rng.below(200)).min(text.len());
                        text.drain(at..end);
                    }
                    2 => {
                        let much = rng.pick(&["{", "\"a\" ", "\"", "x", "\\", "/"]);
                        let much = much.repeat(1 << (6 + rng.below(12)));
                        text.splice(at..at, much.into_bytes());
                    }
                    // Another value for a key: the text between two quotes.
                    3 => {
                        let quotes: Vec<usize> =
                            (0..text.len()).filter(|&n| text[n] == b'"').collect();
                        let pair = rng.below(quotes.len() / 4) * 4 + 2;
                        if let Some(&[from, to]) = quotes.get(pair..pair + 2) {
                            let edge = match rng.below(3) {
                                0 => rng.pick(&EDGES).to_string(),
                                1 => rng.pick(&FLOATS).to_string(),
                                _ => String::new(),
                            };
                            text.splice(from + 1..to, edge.into_bytes());
                        }
                    }
                    _ => {
                        // Between two entities, or anywhere.
                        let whole = text[at..].iter().position(|&b| b == b'{');
                        let at = at + whole.filter(|_| rng.below(4) > 0).unwrap_or(0);
                        text.splice(at..at, rng.pick(&TEXTS).bytes());
                    }
                }
                replace_lump(&mut map, ENTITIES, &text);
            }
            // Any bytes anywhere.
            10 => {
                for _ in 0..=rng.below(32) {
                    let at = rng.below(map.len());
                    map[at] = rng.next() as u8;
                }
            }
            _ => {
                let end = rng.below(map.len());
                map.truncate(end);
            }
        }
    }
    map
}

/// A file of any other kind with one to four faults, chosen by `seed`: the numbers at its start
/// are its lengths and places, so half of the faults are there.
pub fn damage_any(file: &[u8], seed: u64) -> Vec<u8> {
    let mut file = file.to_vec();
    let rng = &mut Rng(seed);
    for _ in 0..=rng.below(4) {
        let near = if rng.below(2) == 0 { 300 } else { usize::MAX };
        let at = rng.below(file.len().min(near));
        match rng.below(12) {
            0..=4 => {
                let edge = match rng.below(3) {
                    0 => (number(&file, at / 4 * 4) as i32).wrapping_add(rng.pick(&EDGES[..8])),
                    1 => rng.below(file.len() * 2) as i32,
                    _ => rng.pick(&EDGES),
                };
                put(&mut file, at / 4 * 4, &edge.to_le_bytes());
            }
            5 | 6 => put(&mut file, at / 4 * 4, &rng.pick(&FLOATS).to_le_bytes()),
            7 => put(
                &mut file,
                at / 2 * 2,
                &(rng.pick(&EDGES) as i16).to_le_bytes(),
            ),
            8 => {
                for _ in 0..=rng.below(16) {
                    let at = rng.below(file.len());
                    put(&mut file, at, &[rng.next() as u8]);
                }
            }
            9 => {
                let end = (at + rng.below(20)).min(file.len());
                file.drain(at..end);
            }
            10 => {
                let long = [
                    "{",
                    "\"",
                    "\u{e9}",
                    "\u{1f4a3}",
                    "9",
                    "-1.",
                    " ",
                    "\\",
                    "\n",
                ];
                let text = rng.pick(&long).repeat(1 << rng.below(12));
                file.splice(at..at, text.into_bytes());
            }
            _ => file.truncate(at),
        }
    }
    file
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::{damage, damage_any};
    use crate::bsp::BspMap;
    use crate::demo_pack::build_instant_demo_pack;
    use crate::hpak::{HpakArchive, HpakResource, validate_spray_wad};
    use crate::mdl::{self, BoneEvalParams, StudioModel, StudioPoseData};
    use crate::nav::{NavDir, NavFile};
    use crate::spr::GoldSrcSprite;
    use crate::wad::WadArchive;
    use crate::{hpak_console, materials, scheme, test_maps, vgui_font, vgui_res, vgui_scripts};
    use cs_vfs::Vfs;
    use glam::{Mat4, Vec3};

    /// Reads `file` as what its name says and asks for what a game asks for. `false` when it was
    /// refused.
    fn read(name: &str, file: &[u8]) -> bool {
        match name.rsplit('.').next().unwrap_or_default() {
            "mdl" => read_model(file),
            "spr" => GoldSrcSprite::parse(file).is_ok_and(|sprite| {
                for entry in 0..sprite.entries.len() + 1 {
                    for time in [0.0, 0.15, 1e9, -1.0, f32::NAN, f32::INFINITY] {
                        let frame = sprite.frame_index_at(entry, time);
                        assert!(frame.is_none_or(|f| f < sprite.frames.len()));
                    }
                }
                true
            }),
            "wad" => {
                let _ = validate_spray_wad(file, 65536);
                WadArchive::parse(file.to_vec()).is_ok_and(|wad| {
                    for name in wad.entry_names() {
                        let _ = wad.decode_texture(name);
                        let _ = wad.decode_pic(name);
                        let _ = wad.decode_decal(name);
                    }
                    true
                })
            }
            "nav" => NavFile::parse(file).is_ok_and(|nav| {
                let first = &nav.areas[..nav.areas.len().min(40)];
                for (area, other) in first.iter().zip(first.iter().skip(1)) {
                    for at in [Vec3::ZERO, other.center(), Vec3::splat(1e30)] {
                        area.closest_point(at);
                        area.distance_squared_to_point(at);
                    }
                    for dir in NavDir::ALL {
                        area.compute_portal(other, dir);
                    }
                    area.surface_normal();
                }
                nav.to_bytes().is_ok()
            }),
            "hpk" => {
                let digest = hpak_console::Digest {
                    of: |_| [7; 16],
                    hex: |md5| format!("{md5:?}"),
                };
                hpak_console::list("custom", Some(file), digest);
                hpak_console::validate("custom", Some(file), digest);
                hpak_console::extract("custom", "all", Some(file));
                for index in [0, 1, -1, i32::MAX] {
                    hpak_console::remove("custom", index, Some(file));
                }
                HpakArchive::parse(file).is_ok()
            }
            "tga" | "bmp" => {
                let path = format!("gfx/x.{}", &name[name.len() - 3..]);
                let vfs = Vfs::from_memory([(path.clone(), file.to_vec())]);
                let _ = scheme::load_tga_image(&vfs, &path);
                let _ = scheme::load_overview_image_rgba(&vfs, &path);
                scheme::load_image_rgba(&vfs, &path).is_ok()
            }
            _ => {
                read_text(&scheme::decode_valve_text(file));
                true
            }
        }
    }

    fn read_model(file: &[u8]) -> bool {
        mdl::studio_bounds(file);
        mdl::studio_body_variations(file);
        mdl::studio_sequence_motion_metas(file);
        mdl::studio_sequence_linear_movements(file);
        if let Ok(mut pose) = StudioPoseData::parse(file) {
            pose.body_variations();
            pose.movement_box();
            pose.external_groups();
            for sequence in 0..6 {
                pose.sequence_box(sequence);
            }
            for (group, _) in pose.external_groups() {
                let _ = pose.attach_group(group, file);
            }
        }
        let Ok(model) = StudioModel::parse(file) else {
            return false;
        };
        for sequence in (0..model.sequences.len().min(12)).chain([usize::MAX]) {
            for frame in [0.0, 7.4, 1e9, -3.0, f32::NAN] {
                let bones = model.evaluate_bones_full(&BoneEvalParams {
                    sequence,
                    frame,
                    blending: [255, 90],
                    controller: [0, 255, 3, 200],
                    prev_sequence: Some((sequence / 2, frame, true, 0.5)),
                    gait: Some((3, frame)),
                    ..BoneEvalParams::default()
                });
                model.evaluate_attachments(Mat4::IDENTITY, &bones);
                model.evaluate_bones_merged(&model, &bones);
            }
            model.sequence_motion_meta(sequence);
            model.motion_zero_axes(sequence);
        }
        model.skinned_bounds(0, 0.5);
        model.pelvis_bone_index();
        for skin in [0, 1, -1, i32::MAX] {
            model.resolve_skin_texture(skin, 0);
            model.resolve_skin_texture(skin, 9999);
        }
        true
    }

    fn read_text(text: &str) {
        materials::MaterialTable::default().parse_into(text);
        scheme::VguiColors::parse(text);
        scheme::BackgroundLayout::parse(text, (640, 480));
        scheme::parse_hud_txt(text);
        let tracker = scheme::VguiScheme::parse(text);
        tracker.resolve_color(text);
        let mut words = scheme::LocalizationTable::default();
        words.insert_text(text);
        words.resolve(text);
        scheme::ClassResPanel::parse(text, &words);
        let overview = vgui_scripts::OverviewSpec::parse(text);
        overview.world_to_overview_uv([1.0, 2.0]);
        overview.inset_rect(640.0);
        vgui_scripts::SettingsScript::parse(text);
        vgui_scripts::CommandMenuTree::parse(text);
        vgui_scripts::TitlesTable::parse(text);
        vgui_scripts::GameMenuEntry::parse(text);
        vgui_font::SchemeFontSet::parse(text);
        let doc = vgui_res::VguiResDocument::parse("x.res", text);
        doc.find("x");
        doc.root_frame_index();
        crate::detail::parse_detail_txt(text);
        crate::bsp::parse_entities(text);
    }

    const TEXT: &str = "// all kinds\n\
        global\n{\n\tZOOM\t1.50\n\tORIGIN\t-223\t1097\t-192\n\tROTATED\t0\n}\nlayer\n{\n\
        \tIMAGE\t\"overviews/x.bmp\"\n\tHEIGHT\t-192\n}\n\
        $position -1 0.4\n$color 255 180 0\n$fadein 0.1\nGAMEOVER\n{\nThe \u{e9}nd %s1\n}\n\
        DESCRIPTION X { \"a\" { \"A\" { NUMBER 1 15 } { \"5\" } } \"b\" { \"B\" { LIST \"x\" \"1\" } { \"1\" } } }\n\
        \"lang\"\n{\n\"Language\" \"English\"\n\"Tokens\"\n{\n\"Yes\" \"Oui \\\"x\\\"\"\n}\n}\n\
        \"Resource/x.res\"\n{\n\"x\"\n{\n\"ControlName\" \"Frame\"\n\"xpos\" \"c-20\"\n\"wide\" \"f0\"\n}\n}\n\
        Scheme { Colors { \"A\" \"1 2 3 4\" } Borders { \"B\" { Left { \"1\" { \"color\" \"A\" \"offset\" \"0 1\" } } } }\n\
        Fonts { \"Default\" { \"1\" { \"name\" \"Tahoma\" \"tall\" \"16\" \"yres\" \"480 599\" \"range\" \"0x0 0xff\" } } } }\n\
        resolution 800 600 background { resource/a.tga fit 0 0 }\n\
        3\nnumber_0 320 320hud1 0 0 20 24\nC crate01\nBrick/x detail/y 4.0 4.0\n";

    /// Every kind of file a map or a server can bring, and the texts beside them.
    #[test]
    fn no_broken_file_stops_its_reader() {
        let mut hpk = HpakArchive::default();
        let spray = crate::spray::spray_wad(&crate::spray::test_logo(16), [9, 9, 9]).unwrap();
        for (name, md5) in [("a", [1; 16]), ("b", [2; 16])] {
            let resource = HpakResource {
                filename: name.into(),
                res_type: 3,
                index: 0,
                download_size: 0,
                flags: 4,
                md5,
                reserved: [0; 32],
            };
            hpk.insert(resource, spray.clone()).unwrap();
        }
        let pack = build_instant_demo_pack().layered_entries();
        let of_kind = |kind: &str, most: usize| {
            let mut found: Vec<_> = pack.iter().filter(|(n, _)| n.ends_with(kind)).collect();
            // The small ones: more of the faults are at a place that is read.
            found.sort_by_key(|(_, bytes)| bytes.len());
            found.truncate(most);
            found.into_iter().cloned().collect::<Vec<_>>()
        };
        for (kind, mut files, rounds) in [
            ("mdl", of_kind(".mdl", 4), 1500),
            ("spr", of_kind(".spr", 6), 3000),
            ("wad", of_kind(".wad", 3), 1200),
            ("nav", of_kind(".nav", 1), 1500),
            ("tga", of_kind(".tga", 2), 800),
            ("hpk", vec![("c.hpk".into(), hpk.to_bytes().unwrap())], 3000),
            ("txt", vec![("x.txt".into(), TEXT.into())], 4000),
        ] {
            if kind == "tga" {
                files.push(("x.bmp".into(), crate::spray::test_logo(24)));
            }
            assert!(!files.is_empty(), "{kind}");
            for (name, whole) in &files {
                assert!(read(name, whole), "{name}");
            }
            let start = Instant::now();
            let mut accepted = 0;
            for seed in 0..rounds {
                let (name, whole) = &files[seed as usize % files.len()];
                let one = Instant::now();
                // The name is in the output when it does stop.
                println!("{name} {seed}");
                accepted += u32::from(read(name, &damage_any(whole, seed)));
                assert!(one.elapsed().as_secs() < 3, "{:?}", one.elapsed());
            }
            println!("{kind}: {accepted} of {rounds}, {:?}", start.elapsed());
            assert!(u64::from(accepted) > rounds / 20, "{kind}: {accepted}");
        }
    }

    /// A few hundred broken files; `cargo xtask map-damage` tries many more, with a
    /// server and players on them.
    #[test]
    fn no_broken_map_stops_the_loader() {
        let nothing = Vfs::from_memory([]);
        let maps: Vec<_> = test_maps::all();
        let maps: Vec<_> = maps.iter().map(|m| (m.name, m.source.compile())).collect();
        let mut loaded = 0;
        for seed in 0..600 {
            let (name, whole) = &maps[seed as usize % maps.len()];
            // The name is in the output when it does stop.
            println!("{name} {seed}");
            if let Ok(map) = BspMap::parse(name, &damage(whole, seed), &nothing) {
                loaded += 1;
                let _ = map.build_world_face_meshes();
                let _ = map.build_face_dlight_infos();
                let _ = map.find_leaf(glam::Vec3::splat(33.0));
            }
        }
        assert!(
            loaded > 100,
            "only {loaded} loaded: the damage is too coarse"
        );
    }
}
