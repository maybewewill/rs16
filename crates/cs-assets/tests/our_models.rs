//! The lists of points, normals and triangles in every model that we made ourselves.

use std::path::{Path, PathBuf};

fn int(file: &[u8], at: usize) -> usize {
    let four = file[at..at + 4].try_into().unwrap();
    usize::try_from(i32::from_le_bytes(four)).unwrap()
}

fn short(file: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([file[at], file[at + 1]])
}

/// What is wrong with the lists of a model.
fn faults(file: &[u8]) -> Vec<String> {
    let mut faults = Vec::new();
    let bones = int(file, 140);
    for part in 0..int(file, 204) {
        let part = int(file, 208) + part * 76;
        for model in 0..int(file, part + 64) {
            let model = int(file, part + 72) + model * 112;
            let of_model = |n: usize| int(file, model + 72 + n * 4);
            let [
                meshes,
                mesh_at,
                points,
                point_bones,
                _,
                normals,
                normal_bones,
                _,
            ] = std::array::from_fn(of_model);
            for (what, at, count) in [
                ("point", point_bones, points),
                ("normal", normal_bones, normals),
            ] {
                if file[at..at + count].iter().any(|b| *b as usize >= bones) {
                    faults.push(format!("a {what} hangs on a bone that is not there"));
                }
            }
            // The normals of the first mesh come first, then those of the second, and so on.
            let mut first = 0;
            for mesh in 0..meshes {
                let at = mesh_at + mesh * 20;
                let own = first..first + int(file, at + 12);
                first = own.end;
                let mut at = int(file, at + 4);
                loop {
                    let corners = short(file, at).unsigned_abs() as usize;
                    at += 2;
                    if corners == 0 {
                        break;
                    }
                    for corner in 0..corners {
                        let [point, normal] =
                            [0, 2].map(|n| short(file, at + corner * 8 + n) as usize);
                        if point >= points || !own.contains(&normal) {
                            faults.push(format!(
                                "mesh {mesh} has the normals {own:?} and uses {normal}"
                            ));
                        }
                    }
                    at += corners * 8;
                }
            }
            if first != normals {
                faults.push(format!(
                    "the model has {normals} normals, its meshes have {first}"
                ));
            }
        }
    }
    faults.dedup();
    faults.truncate(3);
    faults
}

fn models_in(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().unwrap() != "target" {
                models_in(&path, found);
            }
        } else if path.extension().is_some_and(|e| e == "mdl") {
            found.push(path);
        }
    }
}

#[test]
fn every_mesh_of_our_models_has_its_own_normals() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    for folder in ["crates", "mods"] {
        models_in(&root.join(folder), &mut found);
    }
    assert!(found.len() >= 10, "{found:?}");
    let mut wrong = Vec::new();
    for path in found {
        for fault in faults(&std::fs::read(&path).unwrap()) {
            wrong.push(format!("{}: {fault}", path.display()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
