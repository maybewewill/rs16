//! Writes the model file: version 10 of the format, as the game loads it.

use crate::moves::{Move, Moves};
use crate::shape::Rgb;
use crate::skeleton::{self, Bone, Placed, Pose, arm, leg};
use crate::skin::{HOLE, Skin, Texture};
use glam::{EulerRot, Quat, Vec3, vec3};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

/// The 255 colours a texture needs most: cuts the box of all its colours in halves again and again.
/// The last number stands for the holes.
fn palette(pixels: &[Rgb]) -> (Vec<u8>, Vec<[u8; 3]>) {
    let seen = (0..pixels.len()).filter(|n| pixels[*n] != HOLE);
    let mut parts: Vec<Vec<usize>> = vec![seen.collect()];
    let widest = |part: &Vec<usize>| {
        let spread = |c: usize| {
            let all = part.iter().map(|i| pixels[*i][c]);
            all.clone().fold(f32::MIN, f32::max) - all.fold(f32::MAX, f32::min)
        };
        let all = [0, 1, 2].map(|c| (spread(c) * (part.len() as f32).powf(0.25), c));
        all.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
    };
    let mut sizes = vec![widest(&parts[0])];
    while parts.len() < 255 {
        let all = sizes.iter().enumerate();
        let (n, (size, c)) = all.max_by(|a, b| a.1.0.total_cmp(&b.1.0)).unwrap();
        let (size, c) = (*size, *c);
        if size < 1.0 {
            break;
        }
        let mut part = std::mem::take(&mut parts[n]);
        part.sort_by(|a, b| pixels[*a][c].total_cmp(&pixels[*b][c]));
        let high = part.split_off(part.len() / 2);
        sizes[n] = widest(&part);
        sizes.push(widest(&high));
        parts[n] = part;
        parts.push(high);
    }
    let mut out = vec![255; pixels.len()];
    let mut colours = vec![[0; 3]; 256];
    for (n, part) in parts.iter().enumerate() {
        for i in part {
            out[*i] = n as u8;
        }
        let mean = |c: usize| part.iter().map(|i| pixels[*i][c]).sum::<f32>() / part.len() as f32;
        colours[n] = [0, 1, 2].map(|c| mean(c).clamp(0.0, 255.0) as u8);
    }
    (out, colours)
}

/// The file in the making.
struct File(Vec<u8>);

impl File {
    fn int(&mut self, at: usize, value: usize) {
        self.0[at..at + 4].copy_from_slice(&(value as i32).to_le_bytes());
    }

    fn float(&mut self, at: usize, value: f32) {
        self.0[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn vec(&mut self, at: usize, v: Vec3) {
        for (n, x) in v.to_array().into_iter().enumerate() {
            self.float(at + n * 4, x);
        }
    }

    fn text(&mut self, at: usize, text: &str) {
        self.0[at..at + text.len()].copy_from_slice(text.as_bytes());
    }

    /// Room for something at a whole number of words; where it begins.
    fn room(&mut self, size: usize) -> usize {
        let at = self.0.len().next_multiple_of(4);
        self.0.resize(at + size, 0);
        at
    }
}

/// Place and angles of a bone against its parent: X, Y, Z and the turns around them.
type Six = [f32; 6];

fn against_parent(bones: &[Bone], placed: &Placed, middle: Vec3) -> Vec<Six> {
    let of = |n: usize| {
        let (at, turn) = placed[n];
        (at - middle, (turn * bones[n].turn).normalize())
    };
    let own = |n: usize| {
        let (at, turn) = of(n);
        let (at, turn) = bones[n].parent.map_or((at, turn), |parent| {
            let (from, base) = of(parent);
            (base.inverse() * (at - from), base.inverse() * turn)
        });
        let (z, y, x) = turn.to_euler(EulerRot::ZYX);
        [at.x, at.y, at.z, x, y, z]
    };
    (0..bones.len()).map(own).collect()
}

/// The same angles written so that they are near the ones before: both ways to write a turn, and
/// whole rounds more or less.
fn near(before: &Six, now: Six) -> Six {
    let close = |a: [f32; 3]| {
        let whole = |n: usize| a[n] - ((a[n] - before[3 + n]) / TAU).round() * TAU;
        [whole(0), whole(1), whole(2)]
    };
    let far = |a: &[f32; 3]| (0..3).map(|n| (a[n] - before[3 + n]).abs()).sum::<f32>();
    let ways = [
        close([now[3], now[4], now[5]]),
        close([now[3] + PI, PI - now[4], now[5] + PI]),
    ];
    let best = if far(&ways[0]) <= far(&ways[1]) {
        ways[0]
    } else {
        ways[1]
    };
    [now[0], now[1], now[2], best[0], best[1], best[2]]
}

/// A movement as the file has it: for each blend and picture the six values of every bone.
type Track = Vec<Vec<Vec<Six>>>;

/// The numbers of one value over the pictures: runs of `total` pictures with `valid` numbers, of
/// which the last one stays.
fn packed(values: &[i16]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < values.len() {
        let same = |n: usize| values[n..].iter().take_while(|v| **v == values[n]).count();
        let mut valid = 1;
        while at + valid < values.len() && valid < 254 && same(at + valid - 1) < 4 {
            valid += 1;
        }
        let total = (valid - 1 + same(at + valid - 1)).min(255);
        out.extend([valid as u8, total as u8]);
        for v in &values[at..at + valid] {
            out.extend(v.to_le_bytes());
        }
        at += total;
    }
    out
}

/// The steps in which places and angles are written: too small to be seen, and equal numbers
/// take no room.
const FINEST: [f32; 6] = [0.004, 0.004, 0.004, 0.0008, 0.0008, 0.0008];

/// The bones whose skin makes a hit box, in the order in which the game knows them, and the part
/// of the body that is hit.
fn hit_boxes() -> Vec<(Vec<usize>, usize)> {
    let mut all = vec![(vec![skeleton::PELVIS, 2], 3)];
    for (right, group) in [(false, 6), (true, 7)] {
        let own = |b| leg(right, b);
        all.push((vec![own(leg::THIGH), own(leg::HIP), own(leg::KNEE)], group));
        all.push((vec![own(leg::CALF)], group));
        all.push((vec![own(leg::FOOT), own(leg::TOES), own(leg::ANKLE)], group));
    }
    all.push((vec![3], 3));
    all.push((vec![4], 2));
    all.push((vec![skeleton::CHEST], 2));
    all.push((vec![skeleton::NECK], 2));
    all.push((vec![skeleton::SKULL, skeleton::SKULL + 1], 1));
    for (right, group) in [(false, 4), (true, 5)] {
        let own = |b| arm(right, b);
        all.push((vec![own(arm::COLLAR)], group));
        all.push((
            vec![own(arm::UPPER), own(arm::SHOULDER), own(arm::ELBOW)],
            group,
        ));
        all.push((vec![own(arm::FORE)], group));
        all.push((vec![own(arm::HAND), own(arm::WRIST)], group));
    }
    all
}

/// The smallest box around the skin that hangs on these bones, along the first of them.
fn around(bones: &[Bone], skin: &Skin, held: &[usize]) -> [Vec3; 2] {
    let first = &bones[held[0]];
    let points = skin.vertices.iter().filter(|v| held.contains(&v.bone));
    let mut ends = [Vec3::MAX, Vec3::MIN];
    for p in points.map(|v| first.turn.inverse() * (v.at - first.at)) {
        ends = [ends[0].min(p), ends[1].max(p)];
    }
    ends
}

fn texture(f: &mut File, head: usize, t: &Texture) {
    let (pixels, colours) = palette(&t.pixels);
    let at = f.room(0);
    f.0.extend(pixels);
    f.0.extend(colours.iter().flatten());
    f.text(head, t.name);
    // The last colour is not drawn.
    f.int(head + 64, if t.pixels.contains(&HOLE) { 0x40 } else { 0 });
    f.int(head + 68, t.size[0]);
    f.int(head + 72, t.size[1]);
    f.int(head + 76, at);
}

/// The file of a model. `place` puts the bones into a pose, `hands` are the bones of the right and
/// the left hand. Only a `body` can be hit.
pub fn write<P>(
    name: &str,
    bones: &[Bone],
    skin: &Skin,
    moves: &Moves<P>,
    place: impl Fn(&Move<P>, &P) -> Placed,
    hands: [usize; 2],
    body: bool,
) -> Vec<u8> {
    let mut f = File(vec![0; 244]);
    f.text(0, "IDST");
    f.int(4, 10);
    f.text(8, name);

    // The upright body is where all values begin.
    let upright: Placed = bones.iter().map(|b| (b.at, Quat::IDENTITY)).collect();
    let rest = against_parent(bones, &upright, moves.all[0].middle);
    let tracks: Vec<Track> = moves
        .all
        .iter()
        .map(|m| blends(bones, m, &place, &rest))
        .collect();

    let count = bones.len();
    let mut scale = vec![FINEST; count];
    for pose in tracks.iter().flatten().flatten() {
        for bone in 0..count {
            for n in 0..6 {
                let far = (pose[bone][n] - rest[bone][n]).abs() / 32_700.0;
                scale[bone][n] = scale[bone][n].max(far);
            }
        }
    }
    let at = f.room(count * 112);
    f.int(140, count);
    f.int(144, at);
    for (n, bone) in bones.iter().enumerate() {
        let own = at + n * 112;
        f.text(own, &bone.name);
        f.int(own + 32, bone.parent.unwrap_or(usize::MAX));
        for k in 0..6 {
            f.int(own + 40 + k * 4, usize::MAX);
            f.float(own + 64 + k * 4, rest[n][k]);
            f.float(own + 88 + k * 4, scale[n][k]);
        }
    }

    let mut boxes: Vec<(usize, usize, [Vec3; 2])> = Vec::new();
    if body {
        let own = |(held, group): (Vec<usize>, usize)| (held[0], group, around(bones, skin, &held));
        boxes.extend(hit_boxes().into_iter().map(own));
        // The game counts on the box of the shield, which it leaves out for whoever has none.
        let shield = [vec3(-14.0, -16.0, -3.0), vec3(12.0, 16.0, 3.0)];
        boxes.push((arm(false, arm::HAND), 8, shield));
    }
    let at = f.room(boxes.len() * 32);
    f.int(156, boxes.len());
    f.int(160, at);
    for (n, (bone, group, ends)) in boxes.iter().enumerate() {
        f.int(at + n * 32, *bone);
        f.int(at + n * 32 + 4, *group);
        f.vec(at + n * 32 + 8, ends[0]);
        f.vec(at + n * 32 + 20, ends[1]);
    }

    let at = f.room(104);
    f.text(at, "default");
    f.int(172, 1);
    f.int(176, at);

    // The movements, and then the list in which several names share one of them.
    let data: Vec<usize> = tracks
        .iter()
        .map(|t| animation(&mut f, t, &rest, &scale))
        .collect();
    let at = f.room(moves.list.len() * 176);
    f.int(164, moves.list.len());
    f.int(168, at);
    for (n, (name, of)) in moves.list.iter().enumerate() {
        let (m, data) = (&moves.all[*of], data[*of]);
        let own = at + n * 176;
        f.text(own, name);
        f.float(own + 32, m.fps);
        f.int(own + 36, m.looped as usize);
        f.int(own + 40, m.activity.0);
        f.int(own + 44, m.activity.1);
        f.int(own + 56, m.blends[0].len());
        // It moves along X.
        f.int(own + 68, if m.stride > 0.0 { 64 } else { 0 });
        f.float(own + 76, m.stride);
        let reach = if m.lies { 60.0 } else { 34.0 };
        f.vec(own + 96, vec3(-reach, -reach, -m.middle.z));
        f.vec(own + 108, vec3(reach, reach, 38.0));
        f.int(own + 120, m.blends.len());
        f.int(own + 124, data);
        if m.blends.len() == 9 {
            f.int(own + 128, 8);
            f.float(own + 136, -90.0);
            f.float(own + 144, 90.0);
        } else {
            f.float(own + 144, 1.0);
        }
    }

    triangles(&mut f, bones, skin);

    // Where the game would put the fire of a gun.
    let at = f.room(2 * 88);
    f.int(212, 2);
    f.int(216, at);
    for (n, hand) in hands.into_iter().enumerate() {
        f.int(at + n * 88 + 36, hand);
        f.vec(at + n * 88 + 40, vec3(8.0, 0.0, 0.0));
    }

    let count = skin.textures.len();
    let head = f.room(count * 80);
    let skins = f.room(count * 2);
    for n in 0..count {
        f.0[skins + n * 2] = n as u8;
    }
    let data = f.room(0);
    for (n, t) in skin.textures.iter().enumerate() {
        texture(&mut f, head + n * 80, t);
    }
    let counts = [
        (180, count),
        (184, head),
        (188, data),
        (192, count),
        (196, 1),
        (200, skins),
    ];
    for (at, value) in counts {
        f.int(at, value);
    }
    let length = f.0.len();
    f.int(72, length);
    f.0
}

/// The values of all bones for every pose of a movement.
fn blends<P>(
    bones: &[Bone],
    m: &Move<P>,
    place: impl Fn(&Move<P>, &P) -> Placed,
    rest: &[Six],
) -> Track {
    let row = |poses: &Vec<P>| {
        let mut before = rest.to_vec();
        let values = |pose: &P| {
            let now = against_parent(bones, &place(m, pose), m.middle);
            before = before.iter().zip(now).map(|(b, n)| near(b, n)).collect();
            before.clone()
        };
        poses.iter().map(values).collect()
    };
    m.blends.iter().map(row).collect()
}

/// The bones in a pose; somebody who lies is lifted out of the floor.
pub fn placed(bones: &[Bone], skin: &Skin, m: &Move, pose: &Pose) -> Placed {
    let mut placed = skeleton::place(bones, pose);
    if m.lies {
        let height = |v: &crate::skin::Vertex| {
            let (at, turn) = placed[v.bone];
            (at + turn * (v.at - bones[v.bone].at)).z
        };
        let lowest = skin.vertices.iter().map(height).fold(f32::MAX, f32::min);
        for bone in &mut placed {
            bone.0.z -= lowest.min(0.0);
        }
    }
    placed
}

/// Writes the values of a movement; where they begin.
fn animation(f: &mut File, t: &Track, rest: &[Six], scale: &[Six]) -> usize {
    let count = rest.len();
    let start = f.room(t.len() * count * 12);
    let mut known: HashMap<Vec<u8>, usize> = HashMap::new();
    for (blend, poses) in t.iter().enumerate() {
        for bone in 0..count {
            let own = start + (blend * count + bone) * 12;
            for n in 0..6 {
                let value = |pose: &Vec<Six>| {
                    ((pose[bone][n] - rest[bone][n]) / scale[bone][n]).round() as i16
                };
                let values: Vec<i16> = poses.iter().map(value).collect();
                if values.iter().all(|v| *v == 0) {
                    continue;
                }
                let bytes = packed(&values);
                let at = known
                    .get(&bytes)
                    .copied()
                    .filter(|at| *at > own)
                    .unwrap_or_else(|| {
                        let at = f.0.len();
                        f.0.extend(&bytes);
                        known.insert(bytes, at);
                        at
                    });
                let away = u16::try_from(at - own).expect("a movement of at most 64 KB");
                f.0[own + n * 2..own + n * 2 + 2].copy_from_slice(&away.to_le_bytes());
            }
        }
    }
    start
}

/// The triangles.
fn triangles(f: &mut File, bones: &[Bone], skin: &Skin) {
    // Each mesh has its own normals: first all of the first one, then those of the second. A vertex
    // that two of them use has one in each.
    let mut normals: Vec<(usize, usize)> = Vec::new();
    for (texture, strip) in &skin.strips {
        normals.extend(strip.iter().map(|(vertex, _)| (*texture, *vertex)));
    }
    normals.sort_unstable();
    normals.dedup();

    let count = skin.vertices.len();
    let held = f.room(count);
    let places = f.room(count * 12);
    let lit = f.room(normals.len());
    let lights = f.room(normals.len() * 12);
    for (n, v) in skin.vertices.iter().enumerate() {
        let bone = &bones[v.bone];
        f.0[held + n] = v.bone as u8;
        f.vec(places + n * 12, bone.turn.inverse() * (v.at - bone.at));
    }
    for (n, (_, vertex)) in normals.iter().enumerate() {
        let v = &skin.vertices[*vertex];
        f.0[lit + n] = v.bone as u8;
        f.vec(lights + n * 12, bones[v.bone].turn.inverse() * v.normal);
    }
    let mut meshes = Vec::new();
    for texture in 0..skin.textures.len() {
        let start = f.room(0);
        let mut count = 0;
        for (_, strip) in skin.strips.iter().filter(|s| s.0 == texture) {
            f.0.extend((strip.len() as i16).to_le_bytes());
            for (vertex, on) in strip {
                let normal = normals.binary_search(&(texture, *vertex)).unwrap();
                for x in [*vertex, normal, on.x as usize, on.y as usize] {
                    f.0.extend((x as i16).to_le_bytes());
                }
            }
            count += strip.len() - 2;
        }
        f.0.extend(0_i16.to_le_bytes());
        let own = normals.iter().filter(|n| n.0 == texture).count();
        meshes.extend([count, start, texture, own, 0]);
    }
    let mesh_at = f.room(meshes.len() * 4);
    for (n, value) in meshes.iter().enumerate() {
        f.int(mesh_at + n * 4, *value);
    }
    let model = f.room(112);
    f.text(model, "zombie");
    let of_model = [
        meshes.len() / 5,
        mesh_at,
        count,
        held,
        places,
        normals.len(),
        lit,
        lights,
    ];
    for (n, value) in of_model.into_iter().enumerate() {
        f.int(model + 72 + n * 4, value);
    }
    let part = f.room(76);
    f.text(part, "studio");
    for (at, value) in [(64, 1), (68, 1), (72, model)] {
        f.int(part + at, value);
    }
    f.int(204, 1);
    f.int(208, part);
}
