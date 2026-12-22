//! The mixer against retail's own: `fixtures/snd_mix.txt` is a list of scenes and what the
//! functions of `hw.dll` build 10210 did with them, run in an x86 emulator. The samples are noise
//! both sides generate. Every answer has to be the same: PCM, channel state, mouths, random draws.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use cs_client::audio::SentenceTable;
use cs_client::audio::sfx::{Sfx, SfxData, load_sfx};
use cs_client::audio::snd_mix::{Sample, SndMix, Start, Word};
use glam::Vec3;

fn crc32(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let mut crc = !0u32;
    for b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

fn noise(seed: u32, n: usize, amp: i32, wide: bool) -> Vec<i32> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
            let v = if wide {
                ((x >> 8) & 0xffff) as i32 - 32_768
            } else {
                ((x >> 16) & 0xff) as i32 - 128
            };
            (v * amp) >> 8
        })
        .collect()
}

/// `rate bits channels samples seed amp cue mark claimed-bytes format-tag`.
fn wav(a: &[i32]) -> Vec<u8> {
    let (rate, bits, ch, n, seed, amp) = (a[0], a[1], a[2], a[3], a[4], a[5]);
    let (cue, mark, claim, tag) = (a[6], a[7], a[8], a[9]);
    let count = (n * ch) as usize;
    let data: Vec<u8> = match bits {
        8 => noise(seed as u32, count, amp, false)
            .iter()
            .map(|v| (v + 128) as u8)
            .collect(),
        16 => noise(seed as u32, count, amp, true)
            .iter()
            .flat_map(|&v| (v as i16).to_le_bytes())
            .collect(),
        _ => vec![0; count * bits as usize / 8],
    };
    let mut b = Vec::new();
    let put = |b: &mut Vec<u8>, v: i32| b.extend(v.to_le_bytes());
    b.extend(b"fmt ");
    put(&mut b, 16);
    put(&mut b, tag | ch << 16);
    put(&mut b, rate);
    put(&mut b, rate * ch * bits / 8);
    put(&mut b, (ch * bits / 8) | (bits << 16));
    if cue >= 0 {
        b.extend(b"cue ");
        for v in [28, 1, 1, cue, 0x6174_6164, 0, 0, cue] {
            put(&mut b, v);
        }
    }
    if mark >= 0 {
        b.extend(b"LIST");
        put(&mut b, 32);
        b.extend(b"adtlltxt");
        for v in [20, 1, mark] {
            put(&mut b, v);
        }
        b.extend(b"mark\0\0\0\0\0\0\0\0");
    }
    b.extend(b"data");
    put(&mut b, if claim >= 0 { claim } else { data.len() as i32 });
    b.extend(data);
    let mut out = b"RIFF".to_vec();
    put(&mut out, 4 + b.len() as i32);
    out.extend(b"WAVE");
    out.extend(b);
    out
}

struct Scene {
    mix: SndMix,
    files: HashMap<String, Vec<u8>>,
    loaded: HashMap<String, Option<Arc<Sfx>>>,
    sentences: SentenceTable,
    ents: HashMap<i32, Vec3>,
    as_8bit: bool,
}

impl Scene {
    fn new(volume: f32, hisound: bool) -> Self {
        let mut mix = SndMix::new();
        mix.set_hisound(hisound);
        mix.volume = volume;
        mix.view_entity = 1;
        Self {
            mix,
            files: HashMap::new(),
            loaded: HashMap::new(),
            sentences: SentenceTable::default(),
            ents: HashMap::new(),
            as_8bit: false,
        }
    }

    fn sfx(&mut self, name: &str) -> Option<Arc<Sfx>> {
        if !self.loaded.contains_key(name) {
            let sfx = self
                .files
                .get(name)
                .and_then(|w| load_sfx(name, w, self.mix.hisound(), self.as_8bit))
                .map(Arc::new);
            self.loaded.insert(name.to_string(), sfx);
        }
        self.loaded[name].clone()
    }

    fn sample(&mut self, name: &str) -> Sample {
        if name.starts_with('!') {
            return match self.sentences.resolve(name) {
                Some(words) => Sample::Sentence(
                    words
                        .iter()
                        .map(|w| Word::from_vox(w, self.sfx(&w.path)))
                        .collect(),
                ),
                None => Sample::Missing {
                    name: name.into(),
                    sentence: true,
                },
            };
        }
        match self.sfx(name) {
            Some(sfx) => Sample::Sfx(sfx),
            None => Sample::Missing {
                name: name.into(),
                sentence: false,
            },
        }
    }
}

fn floats(a: &[&str]) -> Vec<f32> {
    a.iter().map(|s| s.parse().unwrap()).collect()
}

fn vec3(a: &[&str]) -> Vec3 {
    Vec3::from_slice(&floats(&a[..3]))
}

#[test]
fn mixes_like_the_retail_engine() {
    let text = include_str!("fixtures/snd_mix.txt");
    let mut scene = Scene::new(0.7, true);
    let mut title = "";
    // Every `wav` line so far; `again` takes a run of them.
    let mut wavs = Vec::new();
    let mut answers: std::collections::VecDeque<String> = Default::default();
    let mut checked: HashMap<&str, usize> = HashMap::new();
    let mut failed_scenes = Vec::new();
    let mut report = String::new();
    for (number, line) in text.lines().enumerate() {
        if line.starts_with('#') {
            continue;
        }
        if line.starts_with('=') {
            let got = answers.pop_front().expect("an answer without a question");
            let kind = line.split(' ').next().unwrap();
            *checked.entry(kind).or_default() += 1;
            if got.trim_end() != line.trim_end() && failed_scenes.last() != Some(&title) {
                failed_scenes.push(title);
                if failed_scenes.len() <= 12 {
                    writeln!(
                        report,
                        "{title}, line {}:\n  retail {line}\n  ours   {got}",
                        number + 1
                    )
                    .unwrap();
                }
            }
            continue;
        }
        assert!(answers.is_empty(), "line {}: unread answers", number + 1);
        let words: Vec<&str> = line.split(' ').collect();
        let (cmd, a) = (words[0], &words[1..]);
        let int = |i: usize| a[i].parse::<i32>().unwrap();
        match cmd {
            "scene" => title = a[0],
            "mixer" => scene = Scene::new(a[0].parse().unwrap(), a[1] == "1"),
            "wav" => {
                wavs.push((a[0], line));
                let args: Vec<i32> = (1..a.len()).map(int).collect();
                scene.files.insert(a[0].to_string(), wav(&args));
            }
            "again" => {
                for &(name, line) in &wavs[int(0) as usize..int(1) as usize] {
                    let args: Vec<i32> = line
                        .split(' ')
                        .skip(2)
                        .map(|v| v.parse().unwrap())
                        .collect();
                    scene.files.insert(name.to_string(), wav(&args));
                }
            }
            "load" => answers.push_back(match scene.sfx(a[0]) {
                None => "=none".to_string(),
                Some(s) => {
                    let (width, crc) = match &s.data {
                        SfxData::I8(d) => (1, crc32(d.iter().map(|&v| v as u8))),
                        SfxData::I16(d) => (2, crc32(d.iter().flat_map(|v| v.to_le_bytes()))),
                    };
                    format!(
                        "=sfx {} {} {} {width} {crc:08x}",
                        s.len(),
                        s.loop_start,
                        s.speed
                    )
                }
            }),
            "sentence" => scene.sentences.parse_append(&line["sentence ".len()..]),
            "set" => {
                let v: f32 = a[1].parse().unwrap();
                let m = &mut scene.mix;
                match a[0] {
                    "room" => m.room_type = v,
                    "waterroom" => m.water_room_type = v,
                    "roomoff" => m.room_off = v != 0.0,
                    "volume" => m.volume = v,
                    "duck" => m.set_duck(v),
                    "timescale" => m.timescale = v,
                    "loadas8bit" => scene.as_8bit = v != 0.0,
                    "water" => m.water_level = v as u8,
                    "view" => m.view_entity = v as i32,
                    other => panic!("set {other}"),
                }
            }
            "listener" => {
                scene.mix.listener_origin = vec3(a);
                scene.mix.listener_right = vec3(&a[3..]);
            }
            "ent" => {
                let mut at = vec3(&a[1..]);
                if a[4] != "-" {
                    at = cs_client::audio::mixer::brush_model_sound_origin(
                        at,
                        vec3(&a[4..]),
                        vec3(&a[7..]),
                    );
                }
                scene.ents.insert(int(0), at);
            }
            "dyn" | "sta" => {
                let f = floats(&a[3..8]);
                let start = Start {
                    entity: int(0),
                    channel: int(1),
                    origin: Vec3::from_slice(&f[..3]),
                    volume: f[3],
                    attenuation: f[4],
                    flags: int(8) as u16,
                    pitch: int(9),
                    stream: false,
                };
                // Following an entity starts with the start, not with the next update.
                let start = Start {
                    origin: scene
                        .ents
                        .get(&start.entity)
                        .copied()
                        .unwrap_or(start.origin),
                    ..start
                };
                let sample = scene.sample(a[2]);
                if cmd == "dyn" {
                    scene.mix.start_dynamic(&start, &sample);
                } else {
                    scene.mix.start_static(&start, &sample);
                }
            }
            "say" => {
                let pcm: Vec<i16> = noise(int(2) as u32, int(1) as usize, int(3), true)
                    .iter()
                    .map(|&v| v as i16)
                    .collect();
                scene.mix.push_voice(int(0), &pcm);
            }
            "idle" => scene.mix.voice_idle(a[0].parse().unwrap()),
            "stop" => scene.mix.stop_sound(int(0), int(1)),
            "stopall" => scene.mix.stop_all(),
            "update" => {
                let ents = &scene.ents;
                scene.mix.spatialize_all(|e| ents.get(&e).copied());
            }
            "paint" => {
                let mut pcm = Vec::new();
                let end = scene.mix.painted() + int(0);
                scene.mix.paint(end, &mut pcm);
                let peak = pcm.iter().map(|v| i32::from(*v).abs()).max().unwrap();
                let crc = crc32(pcm.iter().flat_map(|v| v.to_le_bytes()));
                answers.push_back(format!("=pcm {crc:08x} {peak}"));
            }
            "chans" => {
                let list: Vec<String> = scene
                    .mix
                    .channels()
                    .map(|c| {
                        format!(
                            "{}:{}:{}:{}:{}:{}:{}:{}:{}",
                            c.index,
                            c.name,
                            c.entity,
                            c.channel,
                            c.left,
                            c.right,
                            c.pos,
                            c.end,
                            c.pitch
                        )
                    })
                    .collect();
                let all = list.join(" ");
                answers.push_back(if list.len() > 6 {
                    format!("=chans {} {:08x}", list.len(), crc32(all.bytes()))
                } else {
                    format!("=chans {all}")
                });
                let open: Vec<String> = scene
                    .mix
                    .mouth_table()
                    .snapshot()
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| **m != 0)
                    .map(|(e, m)| format!("{e}:{m}"))
                    .collect();
                answers.push_back(format!("=mouths {}", open.join(" ")));
                answers.push_back(format!("=rng {}", scene.mix.rng.0));
            }
            other => panic!("unknown command {other}"),
        }
    }
    assert!(
        failed_scenes.is_empty(),
        "{} scenes differ:\n{report}",
        failed_scenes.len()
    );
    // The file itself must not have shrunk.
    assert!(checked["=pcm"] > 2000, "{checked:?}");
    assert!(checked["=chans"] > 1000, "{checked:?}");
    assert!(checked["=sfx"] > 150, "{checked:?}");
}
