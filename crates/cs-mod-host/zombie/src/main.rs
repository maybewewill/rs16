//! Makes the models of the zombie: `cargo run`, in this folder.
//!
//! With `picture FOLDER NAME...` it draws movements into that folder instead: `stand`, `run`,
//! `death1` and so on, `claws` for the hands or `claws:midslash1` for a movement of theirs.
//! `NAME,BLEND,TURN` for another direction of the view of the zombie, and another side to look
//! from.

mod claws;
mod file;
mod grips;
mod moves;
mod picture;
mod shape;
mod skeleton;
mod skin;

use glam::{Mat3, Vec3, vec2, vec3};
use grips::Grip;
use moves::Move;
use skeleton::{Bone, Placed, Pose};
use skin::Skin;

/// The files with their names in this folder.
pub fn files() -> Vec<(&'static str, Vec<u8>)> {
    let (bones, skin) = (skeleton::bones(), skin::body_skin());
    let name = "zombie_torn.mdl";
    let place = |m: &Move, pose: &Pose| file::placed(&bones, &skin, m, pose);
    let hands = [true, false].map(|right| skeleton::arm(right, skeleton::arm::HAND));
    let body = file::write(name, &bones, &skin, &moves::body(), place, hands, true);

    let (bones, skin) = (claws::bones(), claws::skin());
    let own = "v_zombie_torn.mdl";
    let place = |_: &Move<Grip>, grip: &Grip| grips::place(grip);
    let hands = [true, false].map(|right| claws::bone(right, claws::HAND));
    let claws = file::write(own, &bones, &skin, &grips::moves(), place, hands, false);
    vec![(name, body), (own, claws)]
}

fn main() {
    let words: Vec<String> = std::env::args().collect();
    if let [_, command, folder, names @ ..] = &words[..]
        && command == "picture"
    {
        pictures(folder, names);
        return;
    }
    for (name, bytes) in files() {
        println!("{name}: {} bytes", bytes.len());
        std::fs::write(name, bytes).unwrap();
    }
}

/// The places and normals of all vertices when the bones are `placed`.
fn posed(skin: &Skin, bones: &[Bone], placed: &Placed) -> Vec<(Vec3, Vec3)> {
    let of = |v: &skin::Vertex| {
        let (at, turn) = placed[v.bone];
        (at + turn * (v.at - bones[v.bone].at), turn * v.normal)
    };
    skin.vertices.iter().map(of).collect()
}

/// The movement of this name.
fn find<'a, P>(moves: &'a moves::Moves<P>, name: &str) -> &'a Move<P> {
    let own = moves.list.iter().find(|(own, _)| own == name);
    &moves.all[own.unwrap_or_else(|| panic!("no movement {name}")).1]
}

/// The claws as on a screen of the game: `claws` alone is the first picture of `idle` on one of
/// 1280x800, `claws:NAME` twelve pictures of a movement.
fn claws_picture(name: Option<&str>) -> picture::Picture {
    let (skin, bones, moves) = (claws::skin(), claws::bones(), grips::moves());
    for t in &skin.textures {
        println!("{}: {} strips", t.name, skin.strips.len());
    }
    let count: usize = skin.strips.iter().map(|s| s.1.len() - 2).sum();
    println!("{count} triangles, {} vertices", skin.vertices.len());
    let look = |p: &mut picture::Picture, grip: &Grip, corner, size| {
        p.look(
            &skin,
            &posed(&skin, &bones, &grips::place(grip)),
            corner,
            size,
        );
    };
    let Some(name) = name else {
        let mut p = picture::Picture::new([1280, 800]);
        look(
            &mut p,
            &find(&moves, "idle").blends[0][0],
            [0, 0],
            [1280, 800],
        );
        return p;
    };
    let mut p = picture::Picture::new([1920, 900]);
    let poses = &find(&moves, name).blends[0];
    for n in 0..12 {
        let grip = &poses[if name == "idle" { n * 3 } else { n }];
        look(&mut p, grip, [n % 4 * 480, n / 4 * 300], [478, 298]);
    }
    p
}

fn pictures(folder: &str, names: &[String]) {
    let save = |t: &skin::Texture| picture::save_texture(t, &format!("{folder}/{}.ppm", t.name));
    if names.iter().any(|n| n.starts_with("claws")) {
        claws::skin().textures.iter().for_each(save);
    }
    for name in names.iter().filter(|n| n.starts_with("claws")) {
        let p = claws_picture(name.strip_prefix("claws:"));
        p.save(&format!("{folder}/{}.ppm", name.replace(':', "_")));
    }
    if names.iter().all(|n| n.starts_with("claws")) {
        return;
    }
    let (skin, bones, moves) = (skin::body_skin(), skeleton::bones(), moves::body());
    skin.textures.iter().for_each(save);
    let posed = |m: &Move, blend: usize, at: f32| {
        let poses = &m.blends[blend.min(m.blends.len() - 1)];
        let pose = &poses[(at * (poses.len() - 1) as f32).round() as usize];
        posed(&skin, &bones, &file::placed(&bones, &skin, m, pose))
    };
    for name in names.iter().filter(|n| !n.starts_with("claws")) {
        let words: Vec<&str> = name.split(',').collect();
        let number = |n: usize, other: f32| words.get(n).map_or(other, |w| w.parse().unwrap());
        let turned = |degrees: f32| Mat3::from_rotation_z(-degrees.to_radians());
        let mut p = picture::Picture::new([1600, 760]);
        if words[0] == "face" {
            let places = posed(find(&moves, "ref_aim_knife"), 4, 0.0);
            let skull = vec3(12.0, 0.0, 57.0);
            let places: Vec<_> = places.iter().map(|(p, n)| (*p - skull, *n)).collect();
            for (n, turn) in [0.0_f32, 40.0, 90.0].into_iter().enumerate() {
                let at = vec2(0.17 + n as f32 * 0.33, 0.55);
                p.draw(&skin, &places, turned(turn), 27.0, at);
            }
        } else if words[0] == "around" {
            let places = posed(find(&moves, "ref_aim_knife"), 4, 0.0);
            for (n, turn) in [0.0_f32, 45.0, 90.0, 180.0].into_iter().enumerate() {
                let at = vec2(0.12 + n as f32 * 0.24, 0.95);
                p.draw(&skin, &places, turned(turn), 9.6, at);
            }
        } else {
            let m = find(&moves, words[0]);
            for n in 0..12 {
                let places = posed(m, number(1, 4.0) as usize, n as f32 / 11.0);
                let at = vec2(0.09 + (n % 6) as f32 * 0.166, 0.48 + (n / 6) as f32 * 0.49);
                p.draw(&skin, &places, turned(number(2, 90.0)), 4.5, at);
            }
        }
        p.save(&format!("{folder}/{}.ppm", words[0]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(file: &[u8], at: usize) -> usize {
        i32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize
    }

    /// The places of the vertices, each in the space of its bone.
    fn vertices(file: &[u8]) -> Vec<f32> {
        let model = int(file, int(file, 208) + 72);
        let (count, first) = (int(file, model + 80), int(file, model + 88));
        let numbers = file[first..first + count * 12].chunks(4);
        numbers
            .map(|n| f32::from_le_bytes(n.try_into().unwrap()))
            .collect()
    }

    /// Name and number of frames of all movements.
    fn movements(file: &[u8]) -> Vec<(&[u8], usize)> {
        let of = |n: usize| {
            let at = int(file, 168) + n * 176;
            (&file[at..at + 32], int(file, at + 56))
        };
        (0..int(file, 164)).map(of).collect()
    }

    /// The files in this folder are what this program makes. Sines are not the same to the last
    /// bit on every computer, so the numbers may differ a little.
    #[test]
    fn the_files_are_made_by_this_program() {
        for (name, made) in files() {
            let kept = std::fs::read(name).unwrap();
            assert!(made.len().abs_diff(kept.len()) < kept.len() / 100, "{name}");
            // The numbers of bones, hit boxes, textures and parts.
            for at in [140, 156, 180, 204] {
                assert_eq!(int(&made, at), int(&kept, at), "{name}, at {at}");
            }
            assert_eq!(movements(&made), movements(&kept), "{name}");
            let (made, kept) = (vertices(&made), vertices(&kept));
            assert_eq!(made.len(), kept.len(), "{name}");
            assert!(made.len() > 1000, "{name}: {}", made.len());
            for (at, (a, b)) in made.iter().zip(&kept).enumerate() {
                assert!((a - b).abs() < 0.01, "{name}, number {at}: {a} is not {b}");
            }
        }
    }

    /// Where a point is on the screen: 0 in the middle, 1 at its lower and upper edge.
    fn on_screen(p: Vec3) -> glam::Vec2 {
        vec2(-p.y, p.z) / (p.x.max(0.01) * 0.75)
    }

    /// Nobody sees where the forearms end, on no usual screen, and the middle stays free.
    #[test]
    fn the_claws_leave_the_right_places_free() {
        let (skin, bones, moves) = (claws::skin(), claws::bones(), grips::moves());
        let ends = |v: &skin::Vertex| {
            [false, true]
                .iter()
                .any(|right| v.bone == claws::bone(*right, claws::FORE))
                && v.at.distance(bones[v.bone].at) < 3.0
        };
        assert!(skin.vertices.iter().filter(|v| ends(v)).count() > 10);
        for m in &moves.all {
            for (n, grip) in m.blends[0].iter().enumerate() {
                let places = posed(&skin, &bones, &grips::place(grip));
                for (v, (p, _)) in skin.vertices.iter().zip(&places) {
                    let at = on_screen(*p);
                    if ends(v) {
                        let hidden = p.x < 1.0 || at.x.abs() > 16.0 / 9.0 || at.y < -1.0;
                        assert!(hidden, "{}, picture {n}: the end of an arm at {at}", m.name);
                    }
                    if m.name == "idle" {
                        assert!(at.y < -0.03 || p.x < 1.0, "{at} is over the crosshair");
                        assert!(at.x.abs() > 0.05, "{at} is in the middle");
                    }
                }
                // The game cuts off what is nearer than this to the eye. Nobody must see the hole.
                let cut = 4.0;
                let sides = skin.strips.iter().flat_map(|(_, strip)| {
                    let pairs = |far| strip.iter().zip(strip.iter().skip(far));
                    pairs(1).chain(pairs(2))
                });
                for (a, b) in sides {
                    let (a, b) = (places[a.0].0, places[b.0].0);
                    if (a.x < cut) != (b.x < cut) {
                        let at = on_screen(a.lerp(b, (cut - a.x) / (b.x - a.x)));
                        let hidden = at.x.abs() > 16.0 / 9.0 || at.y < -1.0;
                        assert!(hidden, "{}, picture {n}: a hole at {at}", m.name);
                    }
                }
            }
        }
    }
}
