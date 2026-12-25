//! Draws the custom radar with a made-up round into a picture, without a window or a graphics card.
//!
//! A developer tool, not part of the game. It needs a local copy of the original game
//! (`CS16_GAMEDIR`) for the overview pictures; keep what it writes outside the repository.
//!
//! ```text
//! radar_sheet OUT.png [--size 1920x1080] [--map de_dust2] [--team CT] [--at X,Y,Z] [--yaw 90]
//!             [--bomb] [--now SECONDS] [--ground R,G,B] [--cvars "NAME=VALUE;NAME=VALUE"]
//!             [--drawn] [--scores] [--times COUNT]
//! radar_sheet --maps
//! ```
//! With `--bomb` the player has it, `--drawn` takes the picture the client draws of a map without
//! one, `--scores` opens the scoreboard. Only the part of the screen with the radar is written.
//! `--times` draws it that often instead and prints how long one picture takes, first the radar
//! alone, then with the triangles for the card. `--maps` tells for every installed map how long the
//! drawn picture takes, how large it is, and the names of its places.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use cs_assets::bsp::BspMap;
use cs_client::ui::custom_radar::{Eyes, RadarMap, RadarSettings};
use cs_client::ui::hud::{HudAnimState, HudExtrasContext, HudView};
use cs_client::ui::hud_extras::OverviewMapTex;
use cs_client::view::PlayerPose;
use cs_clientcore::HudState;
use cs_clientcore::hud::PlayerScore;
use cs_clientcore::sound::SoundStart;
use cs_cvar::CVarRegistry;
use cs_proto48::messages::SvcMessage;
use cs_proto48::usermsg::CsUserMsg;
use cs_vfs::{Vfs, VfsConfig};
use egui::epaint::{ClippedPrimitive, ImageData, Primitive};
use egui::{ColorImage, Pos2, Rect, TextureId, TexturesDelta, Vec2};
use glam::Vec3;

/// What a graphics card would show: the triangles blended one after the other in the values of the
/// picture, as the client does.
struct Canvas {
    size: [usize; 2],
    pixels: Vec<[f32; 3]>,
    textures: HashMap<TextureId, ColorImage>,
}

impl Canvas {
    fn new(size: [usize; 2], ground: [f32; 3]) -> Self {
        Self {
            size,
            pixels: vec![ground; size[0] * size[1]],
            textures: HashMap::new(),
        }
    }

    fn take_textures(&mut self, delta: &TexturesDelta) {
        for (id, images) in &delta.set {
            for image in images {
                let ImageData::Color(part) = &image.image;
                let Some([x0, y0]) = image.pos else {
                    self.textures.insert(*id, part.as_ref().clone());
                    continue;
                };
                let whole = self.textures.get_mut(id).expect("a texture to change");
                for y in 0..part.size[1] {
                    let from = y * part.size[0];
                    let to = (y0 + y) * whole.size[0] + x0;
                    whole.pixels[to..to + part.size[0]]
                        .copy_from_slice(&part.pixels[from..from + part.size[0]]);
                }
            }
        }
    }

    fn texel(image: &ColorImage, uv: Pos2) -> [f32; 4] {
        let at = |v: f32, size: usize| v * size as f32 - 0.5;
        let (u, v) = (at(uv.x, image.size[0]), at(uv.y, image.size[1]));
        let mut out = [0.0; 4];
        for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let (x, y) = (u.floor() + dx, v.floor() + dy);
            let part = (1.0 - (u - x).abs()) * (1.0 - (v - y).abs());
            let x = x.clamp(0.0, image.size[0] as f32 - 1.0) as usize;
            let y = y.clamp(0.0, image.size[1] as f32 - 1.0) as usize;
            let texel = image.pixels[y * image.size[0] + x].to_array();
            for (o, t) in out.iter_mut().zip(texel) {
                *o += f32::from(t) / 255.0 * part;
            }
        }
        out
    }

    fn draw(&mut self, jobs: &[ClippedPrimitive]) {
        for job in jobs {
            let Primitive::Mesh(mesh) = &job.primitive else {
                continue;
            };
            let image = &self.textures[&mesh.texture_id];
            let clip = job.clip_rect.intersect(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(self.size[0] as f32, self.size[1] as f32),
            ));
            for corners in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = corners.map(|i| mesh.vertices[i as usize]);
                let cross = |p: Pos2, q: Pos2, r: Pos2| (q - p).rot90().dot(r - p);
                let area = cross(a.pos, b.pos, c.pos);
                if area == 0.0 {
                    continue;
                }
                let bounds = Rect::from_points(&[a.pos, b.pos, c.pos]).intersect(clip);
                for y in bounds.top().floor() as usize..bounds.bottom().ceil().max(0.0) as usize {
                    for x in bounds.left().floor() as usize..bounds.right().ceil().max(0.0) as usize
                    {
                        let p = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
                        let parts = [
                            cross(b.pos, c.pos, p) / area,
                            cross(c.pos, a.pos, p) / area,
                            cross(a.pos, b.pos, p) / area,
                        ];
                        // A pixel on an edge belongs to one of the two triangles.
                        let edge = [(b.pos, c.pos), (c.pos, a.pos), (a.pos, b.pos)];
                        let inside = parts.iter().zip(edge).all(|(part, (p, q))| {
                            let d = (q - p) * area.signum();
                            *part > 0.0 || *part == 0.0 && (d.y > 0.0 || d.y == 0.0 && d.x < 0.0)
                        });
                        if !inside || !clip.contains(p) {
                            continue;
                        }
                        let uv = Pos2::new(
                            a.uv.x * parts[0] + b.uv.x * parts[1] + c.uv.x * parts[2],
                            a.uv.y * parts[0] + b.uv.y * parts[1] + c.uv.y * parts[2],
                        );
                        let texel = Self::texel(image, uv);
                        let colors = [a, b, c].map(|v| v.color.to_array());
                        let color: [f32; 4] = std::array::from_fn(|i| {
                            let mix = (0..3).map(|k| f32::from(colors[k][i]) * parts[k]);
                            mix.sum::<f32>() / 255.0 * texel[i]
                        });
                        let pixel = &mut self.pixels[y * self.size[0] + x];
                        for (v, c) in pixel.iter_mut().zip(color) {
                            *v = (*v * (1.0 - color[3]) + c).min(1.0);
                        }
                    }
                }
            }
        }
    }

    fn save(&self, path: &str, part: [usize; 2]) {
        let mut out = Vec::with_capacity(part[0] * part[1] * 3);
        for y in 0..part[1] {
            for pixel in &self.pixels[y * self.size[0]..][..part[0]] {
                out.extend(pixel.map(|v| (v * 255.0).round() as u8));
            }
        }
        let [w, h] = part.map(|v| v as u32);
        image::save_buffer(path, &out, w, h, image::ColorType::Rgb8).expect("the picture");
    }
}

fn send(hud: &mut HudState, decoded: CsUserMsg, now: f64) {
    let msg = SvcMessage::UserMsg {
        id: 70,
        name: "x".into(),
        decoded,
    };
    hud.handle(&msg, now);
}

/// Six players of the team around `me`: two in sight, one with the bomb, one far away with and one
/// without a known direction, one who dies.
fn round(team: &str, me: Vec3, bomb: bool) -> (HudState, Vec<PlayerPose>) {
    let mut hud = HudState {
        health_told: true,
        health: 100,
        ..HudState::default()
    };
    let mut poses = Vec::new();
    let carrier = |has: bool| if has && team == "TERRORIST" { 2 } else { 0 };
    for (number, attrib, at, yaw) in [
        (1, carrier(bomb), [0.0, 0.0], None),
        (2, carrier(!bomb), [-60.0, 560.0], Some(75.0)),
        (3, 0, [820.0, 240.0], Some(180.0)),
        (4, 0, [2600.0, 500.0], Some(0.0)),
        (5, 0, [-1900.0, -1500.0], None),
        (6, 0, [-420.0, -330.0], None),
    ] {
        let score = PlayerScore {
            team: team.into(),
            attrib,
            ..PlayerScore::default()
        };
        hud.players.insert(number, score);
        let origin = me + Vec3::new(at[0], at[1], 0.0);
        if number > 1 {
            hud.radar.insert(number, origin);
        }
        poses.extend(yaw.map(|yaw| PlayerPose {
            number,
            origin,
            yaw,
            seen: false,
        }));
    }
    let bomb = CsUserMsg::BombDrop {
        origin: me + Vec3::new(500.0, -500.0, 0.0),
        planted: false,
    };
    send(&mut hud, bomb, 0.0);
    (hud, poses)
}

/// Makes the picture of every installed map as if it came without one, and tells what it costs.
fn try_all_maps(folder: &str, vfs: &Vfs) {
    let ctx = egui::Context::default();
    // The first texture is the one of the fonts.
    ctx.tex_manager().write().take_delta().clear();
    let mut names = Vec::new();
    for game in ["cstrike", "cstrike_downloads", "valve"] {
        let files = std::fs::read_dir(Path::new(folder).join(game).join("maps"));
        for file in files.into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().to_lowercase();
            names.extend(name.strip_suffix(".bsp").map(str::to_owned));
        }
    }
    names.sort();
    names.dedup();
    for name in names {
        let map = match BspMap::load(vfs, &name) {
            Ok(map) => Arc::new(map),
            Err(error) => {
                println!("{name}: not read: {error}");
                continue;
            }
        };
        let me = map.spawns.first().map_or(Vec3::ZERO, |s| s.position);
        let mut known = RadarMap::default();
        let start = Instant::now();
        let size = loop {
            if known.step(&ctx, Some(&map), Some(vfs), false, me).is_some() {
                break None;
            }
            let mut delta = ctx.tex_manager().write().take_delta();
            let made = delta.set.values().flatten().next().map(|d| d.image.size());
            delta.clear();
            if made.is_some() {
                break made;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        let took = start.elapsed().as_millis();
        let size = size.map_or("NO PICTURE".into(), |[w, h]| format!("{w} x {h}"));
        println!("{name}: {took} ms, {size}, {}", known.told_places());
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).map(String::as_str)
    };
    let numbers = |text: &str| -> [f32; 3] {
        let parts: Vec<f32> = text
            .split(',')
            .map(|v| v.parse().expect("number"))
            .collect();
        parts.try_into().expect("three numbers")
    };
    let out = args.first().expect("the name of the picture");
    let (w, h) = option("--size")
        .unwrap_or("1920x1080")
        .split_once('x')
        .expect("WIDTHxHEIGHT");
    let size: [usize; 2] = [w, h].map(|v| v.parse().expect("a size"));
    let map = option("--map").unwrap_or("de_dust2");
    let team = option("--team").unwrap_or("CT");
    let me = option("--at").map_or(Vec3::new(400.0, 1900.0, 0.0), |v| numbers(v).into());
    let yaw_deg: f32 = option("--yaw").map_or(90.0, |v| v.parse().expect("degrees"));
    let now: f64 = option("--now").map_or(2.0, |v| v.parse().expect("seconds"));
    let ground = option("--ground").map_or([96.0, 84.0, 66.0], numbers);

    let folder = std::env::var("CS16_GAMEDIR").expect("CS16_GAMEDIR");
    let vfs = Vfs::discover(Some(Path::new(&folder)), VfsConfig::default()).expect("the game");
    if out == "--maps" {
        try_all_maps(&folder, &vfs);
        return;
    }
    let ctx = egui::Context::default();
    let overview = OverviewMapTex::load(&ctx, &vfs, map);
    // As if the map came without a picture.
    let overview = overview.filter(|_| !args.iter().any(|a| a == "--drawn"));
    let bsp = BspMap::load(&vfs, map).ok().map(Arc::new);
    let mut known = RadarMap::default();
    // The picture is made beside the game.
    for _ in 0..1500 {
        let line = known.step(&ctx, bsp.as_ref(), Some(&vfs), overview.is_some(), me);
        if let Some(line) = line {
            println!("{line}");
        }
        if overview.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let mut cvars = CVarRegistry::new_with_defaults();
    cvars.set("cl_radar_custom", "1");
    let chosen = option("--cvars").unwrap_or("");
    for (name, value) in chosen.split(';').filter_map(|pair| pair.split_once('=')) {
        cvars.set(name, value);
    }
    let settings = RadarSettings::from_cvars(&cvars).expect("the radar");
    let (mut hud, mut poses) = round(team, me, args.iter().any(|a| a == "--bomb"));
    // One enemy to be seen now, and one who was a moment ago.
    let enemies = if team == "CT" { "TERRORIST" } else { "CT" };
    for (number, at) in [(7, [330.0, 760.0]), (8, [-560.0, 420.0])] {
        let score = PlayerScore {
            team: enemies.into(),
            ..PlayerScore::default()
        };
        hud.players.insert(number, score);
        poses.push(PlayerPose {
            number,
            origin: me + Vec3::new(at[0], at[1], 0.0),
            yaw: 0.0,
            seen: true,
        });
    }
    let mut anim = HudAnimState::default();
    let (mut at, step) = (now - 2.0, 1.0 / 60.0);
    while at < now {
        if at > now - 1.0 {
            hud.players.get_mut(&6).expect("a player").attrib = 1;
        }
        for pose in &mut poses {
            pose.seen = pose.number == 7 || pose.number == 8 && at < now - 1.2;
        }
        let eyes = Eyes {
            number: 1,
            origin: me,
            watched: false,
        };
        anim.radar.step(&settings, &hud, eyes, &poses, at);
        // A step and a shot of the AWP a moment ago.
        for (name, ago, attenuation) in [("step", 0.12, 0.8), ("awp", 0.3, 0.28)] {
            if at <= now - ago && now - ago < at + step {
                let sound = SoundStart::by_name(name, 1, 0, me, 1.0, attenuation, 100);
                anim.radar.hear(&sound, Some(1), at);
            }
        }
        at += step;
    }
    let mut extras = HudExtrasContext {
        anim: Some(&anim),
        overview: overview.as_ref(),
        radar_map: Some(&known),
        scoreboard_open: args.iter().any(|a| a == "--scores"),
        local_team: Some(team),
        local_number: 1,
        ..HudExtrasContext::default()
    };
    extras.apply_cvars(&cvars);
    let view = HudView {
        hud: &hud,
        now,
        time_sec: now as f32,
        names: &BTreeMap::new(),
        owned: &HashSet::new(),
        feed: &[],
        chat: &[],
        center: None,
        weapon_switch_timer: 0.0,
        alive: true,
        suit: true,
        scoped: false,
        origin: me,
        yaw_deg,
    };
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(size[0] as f32, size[1] as f32));
    let begin = || {
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(screen),
            time: Some(now),
            ..egui::RawInput::default()
        });
        ctx.layer_painter(egui::LayerId::background())
    };
    let draw = |painter: &egui::Painter| {
        let vfs = Some(&vfs);
        let name = cs_client::ui::custom_radar::draw(painter, &settings, &view, &extras, vfs, None);
        // The client has the font of the HUD for it.
        if let Some(name) = name {
            let font = egui::FontId::proportional(size[1] as f32 / 72.0);
            let anchor = egui::Align2::CENTER_TOP;
            let shade = egui::Color32::BLACK;
            painter.text(
                name.at + Vec2::splat(1.0),
                anchor,
                name.text,
                font.clone(),
                shade,
            );
            painter.text(name.at, anchor, name.text, font, name.color);
        }
    };
    if let Some(times) = option("--times").map(|v| v.parse::<u32>().expect("a count")) {
        let (mut alone, mut all) = (Vec::new(), Vec::new());
        // What the first picture asks for is made beside the game.
        draw(&begin());
        ctx.end_pass().textures_delta.clear();
        std::thread::sleep(std::time::Duration::from_millis(400));
        for _ in 0..times {
            let painter = begin();
            let start = Instant::now();
            draw(&painter);
            alone.push(start.elapsed().as_secs_f64() * 1e6);
            let mut full = ctx.end_pass();
            full.textures_delta.clear();
            let start = Instant::now();
            let jobs = ctx.tessellate(full.shapes, 1.0);
            all.push(alone[alone.len() - 1] + start.elapsed().as_secs_f64() * 1e6);
            assert!(!jobs.is_empty());
        }
        for (name, mut times) in [("draw", alone), ("draw and triangles", all)] {
            times.sort_by(f64::total_cmp);
            let part = |p: f64| times[(p * (times.len() - 1) as f64) as usize];
            println!(
                "{name}: middle {:.1} us, 95 % {:.1} us",
                part(0.5),
                part(0.95)
            );
        }
        return;
    }
    let mut canvas = Canvas::new(size, ground.map(|v| v / 255.0));
    // What the first picture asks for is made beside the game.
    for last in [false, true] {
        if last {
            std::thread::sleep(std::time::Duration::from_millis(400));
            draw(&begin());
            let mut full = ctx.end_pass();
            canvas.take_textures(&full.textures_delta);
            full.textures_delta.clear();
        }
        let start = Instant::now();
        draw(&begin());
        if !last {
            println!(
                "first picture: {:.1} ms",
                start.elapsed().as_secs_f64() * 1e3
            );
        }
        let mut full = ctx.end_pass();
        canvas.take_textures(&full.textures_delta);
        full.textures_delta.clear();
        if last {
            canvas.draw(&ctx.tessellate(full.shapes, 1.0));
        }
    }
    let part = (size[1] as f32 * 0.42 * settings.size.max(1.0)) as usize;
    canvas.save(out, size.map(|v| v.min(part)));
}
