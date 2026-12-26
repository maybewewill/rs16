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

#[cfg(test)]
mod tests {
    use super::damage;
    use crate::bsp::BspMap;
    use crate::test_maps;
    use cs_vfs::Vfs;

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
