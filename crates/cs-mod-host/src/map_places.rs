//! The named places of a map: boxes, points, spawns and models, one file `configs/places/<map>.toml`
//! for each map. The in-game editor writes it, plugins read it, and it can be changed by hand:
//!
//! ```toml
//! [[box]]
//! name = "shop"
//! min = [-64.0, 0.0, 0.0]
//! max = [64.0, 128.0, 96.0]
//!
//! [[spawn]]
//! name = "start"
//! at = [0.0, 0.0, 36.0]
//! yaw = 180.0
//! team = "ct"
//! ```
//!
//! A file with a mistake is refused as a whole and never written over.

use std::fmt::Write as _;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use cs_mod_api::manifest::is_safe_rel_path;
use glam::Vec3;

/// The folder of the files, among the configs of the server.
pub const PLACES_DIR: &str = "places";
pub const MAX_PLACES: usize = 512;
pub const MAX_NAME: usize = 32;
pub const MAX_NOTE: usize = 96;
const MAX_FILE_BYTES: u64 = 512 * 1024;
/// A map is not larger than this in each direction.
const MAX_COORD: f32 = 32768.0;
/// The smallest side of a box.
const MIN_SIDE: f32 = 1.0;
/// A place counts as looked at when its middle is not further beside the line of sight than this
/// part of the way to it: about 9 degrees.
const BESIDE: f32 = 0.15;

#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Box {
        min: [f32; 3],
        max: [f32; 3],
    },
    Point {
        at: [f32; 3],
        yaw: f32,
    },
    Spawn {
        at: [f32; 3],
        yaw: f32,
        team: PlaceTeam,
    },
    Model {
        at: [f32; 3],
        yaw: f32,
        model: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceTeam {
    Both,
    T,
    Ct,
}

impl Place {
    /// Its word in the file.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Box { .. } => "box",
            Self::Point { .. } => "point",
            Self::Spawn { .. } => "spawn",
            Self::Model { .. } => "model",
        }
    }

    /// Its lower and its upper corner; both are the same point when it is no box.
    fn corners(&self) -> [Vec3; 2] {
        match self {
            Self::Box { min, max } => [(*min).into(), (*max).into()],
            Self::Point { at, .. } | Self::Spawn { at, .. } | Self::Model { at, .. } => {
                [(*at).into(); 2]
            }
        }
    }

    pub fn middle(&self) -> Vec3 {
        let [low, high] = self.corners();
        (low + high) / 2.0
    }

    /// How far a point is from it; 0 in a box.
    pub fn distance(&self, to: Vec3) -> f32 {
        let [low, high] = self.corners();
        to.clamp(low, high).distance(to)
    }

    /// How far its middle is beside a line of sight, as a part of the way to it. Nothing when nobody
    /// would say that they look at it; the line may also go through a box, or begin in it.
    fn beside(&self, eye: Vec3, view: Vec3) -> Option<f32> {
        let way = self.middle() - eye;
        let along = way.dot(view);
        let beside = (way - view * along).length() / along.max(1.0);
        ((along > 0.0 && beside < BESIDE) || self.crosses(eye, view)).then_some(beside)
    }

    fn crosses(&self, eye: Vec3, view: Vec3) -> bool {
        let Self::Box { .. } = self else {
            return false;
        };
        let [low, high] = self.corners();
        let (mut first, mut last) = (0.0_f32, f32::INFINITY);
        for i in 0..3 {
            if view[i].abs() < 1e-6 {
                if eye[i] < low[i] || eye[i] > high[i] {
                    return false;
                }
                continue;
            }
            let (a, b) = ((low[i] - eye[i]) / view[i], (high[i] - eye[i]) / view[i]);
            (first, last) = (first.max(a.min(b)), last.min(a.max(b)));
        }
        first <= last
    }

    /// The same place `by` further.
    #[must_use]
    pub fn moved(&self, by: [f32; 3]) -> Self {
        let add = |p: [f32; 3]| [p[0] + by[0], p[1] + by[1], p[2] + by[2]];
        let mut new = self.clone();
        match &mut new {
            Self::Box { min, max } => (*min, *max) = (add(*min), add(*max)),
            Self::Point { at, .. } | Self::Spawn { at, .. } | Self::Model { at, .. } => {
                *at = add(*at);
            }
        }
        new
    }

    fn check(&self) -> Result<(), String> {
        let inside = |p: &[f32; 3]| p.iter().all(|x| x.is_finite() && x.abs() <= MAX_COORD);
        let (points, yaw) = match self {
            Self::Box { min, max } => ([min, max], 0.0),
            Self::Point { at, yaw } | Self::Spawn { at, yaw, .. } | Self::Model { at, yaw, .. } => {
                ([at, at], *yaw)
            }
        };
        if !points.into_iter().all(inside) {
            return Err(format!("a place is not further out than {MAX_COORD}"));
        }
        if !yaw.is_finite() || yaw.abs() > 360.0 {
            return Err("`yaw` is an angle from -360 to 360".to_string());
        }
        match self {
            Self::Box { min, max } if (0..3).any(|i| max[i] - min[i] < MIN_SIDE) => {
                Err("`min` has to be below `max` on every axis".to_string())
            }
            Self::Model { model, .. } => {
                let file = |folder, end| model.starts_with(folder) && model.ends_with(end);
                let known = file("models/", ".mdl") || file("sprites/", ".spr");
                if known && model.len() <= 63 && is_safe_rel_path(model) {
                    return Ok(());
                }
                Err(
                    "`model` is a file like \"models/w_c4.mdl\" or \"sprites/glow01.spr\""
                        .to_string(),
                )
            }
            _ => Ok(()),
        }
    }
}

/// A place with its name, which others may have, too, and its number on this server.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub id: u32,
    pub name: String,
    /// What it is for, in the words of who made it; may be empty.
    pub note: String,
    pub place: Place,
}

/// The places of the map that runs.
#[derive(Debug, Default)]
pub struct MapPlaces {
    file: Option<PathBuf>,
    list: Vec<Named>,
    /// Why the file was refused.
    broken: Option<String>,
    unsaved: bool,
    next_id: u32,
    revision: u64,
}

fn check_name(name: &str) -> Result<(), String> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    if name.is_empty() || name.len() > MAX_NAME || !name.bytes().all(plain) {
        return Err(format!(
            "a name has 1 to {MAX_NAME} letters, digits, `_` and `-`"
        ));
    }
    Ok(())
}

fn check_note(note: &str) -> Result<(), String> {
    let bad = |c: char| c.is_control() || matches!(c, '"' | '\\' | '#');
    if note.len() > MAX_NOTE || note.contains(bad) {
        return Err(format!(
            "a note has at most {MAX_NOTE} characters, without `\"`, `\\` and `#`"
        ));
    }
    Ok(())
}

/// What a file may be called on every system; the names of maps are free otherwise.
fn is_file_name(map: &str) -> bool {
    let bad = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    !map.is_empty() && !map.starts_with('.') && !map.ends_with(' ') && !map.contains(bad)
}

/// What plugins and players are told of a file: not where the server is on its disk.
pub fn short_name(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    format!("configs/{PLACES_DIR}/{name}")
}

impl MapPlaces {
    /// Reads the places of `map` in the folder `dir`. No file is no mistake: the map has no places
    /// yet.
    pub fn load(&mut self, dir: &Path, map: &str) -> Result<(), String> {
        self.list.clear();
        self.broken = None;
        self.unsaved = false;
        self.file = None;
        self.revision += 1;
        let map = map.rsplit_once("maps/").map_or(map, |(_, name)| name);
        let map = map.trim_end_matches(".bsp").to_ascii_lowercase();
        if !is_file_name(&map) {
            return Ok(());
        }
        let file = dir.join(format!("{map}.toml"));
        let read = read_file(&file);
        self.file = Some(file.clone());
        match read {
            Ok(list) => {
                for (name, note, place) in list {
                    self.insert(name, note, place);
                }
                Ok(())
            }
            Err(why) => {
                self.broken = Some(format!("{}: {why}", short_name(&file)));
                Err(format!("{}: {why}", file.display()))
            }
        }
    }

    fn insert(&mut self, name: String, note: String, place: Place) -> u32 {
        self.next_id += 1;
        let id = self.next_id;
        self.list.push(Named {
            id,
            name,
            note,
            place,
        });
        id
    }

    fn changed(&mut self) {
        self.revision += 1;
        self.unsaved = true;
    }

    pub fn all(&self) -> &[Named] {
        &self.list
    }

    pub fn get(&self, id: u32) -> Option<&Named> {
        self.list.iter().find(|p| p.id == id)
    }

    /// The places within `radius` that are `wanted`, the nearest first.
    pub fn near(&self, at: Vec3, radius: f32, wanted: impl Fn(&&Named) -> bool) -> Vec<&Named> {
        let mut near: Vec<_> = self
            .list
            .iter()
            .filter(wanted)
            .map(|p| (p.place.distance(at), p))
            .filter(|(far, _)| *far <= radius)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter().map(|(_, p)| p).collect()
    }

    /// The places that somebody looks at, the one closest to the line of sight first.
    pub fn in_view(&self, eye: Vec3, view: Vec3) -> Vec<&Named> {
        let mut seen: Vec<_> = self
            .list
            .iter()
            .filter_map(|p| Some((p.place.beside(eye, view)?, p)))
            .collect();
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        seen.into_iter().map(|(_, p)| p).collect()
    }

    /// The boxes with this name, lower and upper corner, in the order of the file.
    pub fn boxes(&self, name: &str) -> Vec<([f32; 3], [f32; 3])> {
        let named = self.list.iter().filter(|p| p.name == name);
        named
            .filter_map(|p| match p.place {
                Place::Box { min, max } => Some((min, max)),
                _ => None,
            })
            .collect()
    }

    /// The files of the models among the places.
    pub fn models(&self) -> impl Iterator<Item = String> + '_ {
        self.list.iter().filter_map(|p| match &p.place {
            Place::Model { model, .. } => Some(model.clone()),
            _ => None,
        })
    }

    /// Another number whenever something may have changed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn unsaved(&self) -> bool {
        self.unsaved
    }

    pub fn add(&mut self, name: &str, place: Place) -> Result<u32, String> {
        check_name(name)?;
        place.check()?;
        if self.list.len() >= MAX_PLACES {
            return Err(format!("a map has at most {MAX_PLACES} places"));
        }
        let id = self.insert(name.to_string(), String::new(), place);
        self.changed();
        Ok(id)
    }

    /// Writes down what a place is for.
    pub fn set_note(&mut self, id: u32, note: &str) -> Result<(), String> {
        check_note(note)?;
        let place = self.list.iter_mut().find(|p| p.id == id);
        place.ok_or("there is no such place any more")?.note = note.to_string();
        self.changed();
        Ok(())
    }

    /// Puts another place, or another name, under the number `id`; the note stays.
    pub fn change(&mut self, id: u32, name: &str, place: Place) -> Result<(), String> {
        check_name(name)?;
        place.check()?;
        let old = self.list.iter_mut().find(|p| p.id == id);
        let old = old.ok_or("there is no such place any more")?;
        old.name = name.to_string();
        old.place = place;
        self.changed();
        Ok(())
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.list.len();
        self.list.retain(|p| p.id != id);
        let gone = self.list.len() < before;
        if gone {
            self.changed();
        }
        gone
    }

    /// Writes the file of the map: to a new file first, so that a crash leaves the old one.
    pub fn save(&mut self) -> Result<PathBuf, String> {
        if let Some(why) = &self.broken {
            return Err(format!(
                "the file has a mistake and is not written over: {why}"
            ));
        }
        let file = self.file.clone().ok_or("this map has no file for places")?;
        let map = file.file_stem().unwrap_or_default().to_string_lossy();
        let text = to_toml(&map, &self.list);
        let write = || -> std::io::Result<()> {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let new = file.with_extension(format!("toml.new{}", std::process::id()));
            std::fs::write(&new, &text)?;
            std::fs::rename(&new, &file).inspect_err(|_| drop(std::fs::remove_file(&new)))
        };
        write().map_err(|e| {
            tracing::warn!("cannot write {}: {e}", file.display());
            format!("cannot write {}: {e}", short_name(&file))
        })?;
        self.unsaved = false;
        Ok(file)
    }
}

/// The name, the note and the place.
type Read = (String, String, Place);

fn read_file(file: &Path) -> Result<Vec<Read>, String> {
    let size = match std::fs::metadata(file) {
        Ok(data) => data.len(),
        // In a browser there are no files.
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::Unsupported) => {
            return Ok(Vec::new());
        }
        Err(e) => return Err(e.to_string()),
    };
    if size > MAX_FILE_BYTES {
        return Err(format!("more than {MAX_FILE_BYTES} bytes"));
    }
    parse(&std::fs::read_to_string(file).map_err(|e| e.to_string())?)
}

fn to_toml(map: &str, list: &[Named]) -> String {
    let mut out = format!("# Places on {map}. Made with /edit, can be changed by hand.\n");
    let point = |p: &[f32; 3]| format!("[{:?}, {:?}, {:?}]", p[0], p[1], p[2]);
    for Named {
        name, note, place, ..
    } in list
    {
        let _ = write!(out, "\n[[{}]]\nname = \"{name}\"\n", place.kind());
        if !note.is_empty() {
            let _ = writeln!(out, "note = \"{note}\"");
        }
        let _ = match place {
            Place::Box { min, max } => {
                write!(out, "min = {}\nmax = {}\n", point(min), point(max))
            }
            Place::Point { at, yaw } => write!(out, "at = {}\nyaw = {yaw:?}\n", point(at)),
            Place::Spawn { at, yaw, team } => {
                let team = match team {
                    PlaceTeam::Both => "",
                    PlaceTeam::T => "team = \"t\"\n",
                    PlaceTeam::Ct => "team = \"ct\"\n",
                };
                write!(out, "at = {}\nyaw = {yaw:?}\n{team}", point(at))
            }
            Place::Model { at, yaw, model } => write!(
                out,
                "at = {}\nyaw = {yaw:?}\nmodel = \"{model}\"\n",
                point(at)
            ),
        };
    }
    out
}

/// One `[[kind]]` with its lines.
#[derive(Default)]
struct Entry {
    kind: String,
    line: usize,
    texts: Vec<(String, String)>,
    points: Vec<(String, [f32; 3])>,
    numbers: Vec<(String, f32)>,
}

fn take<T>(from: &mut Vec<(String, T)>, key: &str) -> Option<T> {
    let at = from.iter().position(|(k, _)| k == key)?;
    Some(from.remove(at).1)
}

impl Entry {
    fn has(&self, key: &str) -> bool {
        self.texts.iter().any(|(k, _)| k == key)
            || self.points.iter().any(|(k, _)| k == key)
            || self.numbers.iter().any(|(k, _)| k == key)
    }

    fn finish(mut self) -> Result<Read, String> {
        let line = self.line;
        let fault = |why: String| format!("line {line}: {why}");
        let need = |key: &str| fault(format!("this place has no `{key}`"));
        let name = take(&mut self.texts, "name").ok_or_else(|| need("name"))?;
        check_name(&name).map_err(fault)?;
        let note = take(&mut self.texts, "note").unwrap_or_default();
        check_note(&note).map_err(fault)?;
        let place = if self.kind == "box" {
            Place::Box {
                min: take(&mut self.points, "min").ok_or_else(|| need("min"))?,
                max: take(&mut self.points, "max").ok_or_else(|| need("max"))?,
            }
        } else {
            let at = take(&mut self.points, "at").ok_or_else(|| need("at"))?;
            let yaw = take(&mut self.numbers, "yaw").unwrap_or(0.0);
            match self.kind.as_str() {
                "point" => Place::Point { at, yaw },
                "spawn" => {
                    let team = match take(&mut self.texts, "team").as_deref() {
                        None => PlaceTeam::Both,
                        Some("t") => PlaceTeam::T,
                        Some("ct") => PlaceTeam::Ct,
                        Some(other) => {
                            return Err(fault(format!("`team` is \"t\" or \"ct\", not {other:?}")));
                        }
                    };
                    Place::Spawn { at, yaw, team }
                }
                _ => {
                    let model = take(&mut self.texts, "model").ok_or_else(|| need("model"))?;
                    Place::Model { at, yaw, model }
                }
            }
        };
        let texts = self.texts.iter().map(|(k, _)| k);
        let points = self.points.iter().map(|(k, _)| k);
        let numbers = self.numbers.iter().map(|(k, _)| k);
        if let Some(key) = texts.chain(points).chain(numbers).next() {
            return Err(fault(format!(
                "a {} has no `{key}` of this form",
                self.kind
            )));
        }
        place.check().map_err(fault)?;
        Ok((name, note, place))
    }
}

/// The part of TOML that these files use. What it does not know is a mistake with its line.
fn parse(text: &str) -> Result<Vec<Read>, String> {
    let mut list = Vec::new();
    let mut entry: Option<Entry> = None;
    let lines = text.strip_prefix('\u{feff}').unwrap_or(text).lines();
    for (at, full) in lines.enumerate() {
        let line = at + 1;
        // No name, note or file has a `#` in it.
        let words = full.split('#').next().unwrap_or("").trim();
        if words.is_empty() {
            continue;
        }
        if let Some(kind) = words.strip_prefix("[[").and_then(|w| w.strip_suffix("]]")) {
            let kind = kind.trim();
            if !matches!(kind, "box" | "point" | "spawn" | "model") {
                return Err(format!(
                    "line {line}: a place is a box, point, spawn or model, not `{kind}`"
                ));
            }
            if let Some(done) = entry.take() {
                list.push(done.finish()?);
            }
            if list.len() >= MAX_PLACES {
                return Err(format!("line {line}: more than {MAX_PLACES} places"));
            }
            entry = Some(Entry {
                kind: kind.to_string(),
                line,
                ..Entry::default()
            });
            continue;
        }
        let Some((key, value)) = words.split_once('=') else {
            return Err(format!("line {line}: not understood"));
        };
        let Some(entry) = entry.as_mut() else {
            return Err(format!(
                "line {line}: this stands before the first [[box]], [[point]], [[spawn]] or \
                 [[model]]"
            ));
        };
        let (key, value) = (key.trim().to_string(), value.trim());
        if entry.has(&key) {
            return Err(format!("line {line}: `{key}` stands here twice"));
        }
        let number = |v: &str| v.trim().parse::<f32>().ok().filter(|x| x.is_finite());
        if let Some(text) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
            if text.contains(['"', '\\']) {
                return Err(format!("line {line}: no `\"` and no `\\` in a text"));
            }
            entry.texts.push((key, text.to_string()));
        } else if let Some(point) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            let numbers: Option<Vec<f32>> = point.split(',').map(number).collect();
            let point = numbers.and_then(|n| <[f32; 3]>::try_from(n).ok());
            let point = point.ok_or_else(|| {
                format!("line {line}: `{key}` has three numbers, like [1.0, 2.0, 3.0]")
            })?;
            entry.points.push((key, point));
        } else if let Some(x) = number(value) {
            entry.numbers.push((key, x));
        } else {
            return Err(format!(
                "line {line}: the value of `{key}` is not understood"
            ));
        }
    }
    if let Some(done) = entry {
        list.push(done.finish()?);
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("places-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, map: &str) -> PathBuf {
            self.0.join(format!("{map}.toml"))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_nearest_and_the_one_in_view() {
        let mut places = MapPlaces::default();
        let point = |x, y| Place::Point {
            at: [x, y, 0.0],
            yaw: 0.0,
        };
        let hall = Place::Box {
            min: [-500.0, -500.0, -50.0],
            max: [500.0, 50.0, 200.0],
        };
        for (name, place) in [
            ("far", point(900.0, 0.0)),
            ("near", point(0.0, 100.0)),
            ("behind", point(-300.0, 60.0)),
            ("hall", hall),
        ] {
            places.add(name, place).unwrap();
        }
        let names = |list: Vec<&Named>| list.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let near = |radius| names(places.near(Vec3::ZERO, radius, |_| true));
        assert_eq!(
            near(400.0),
            ["hall", "near", "behind"],
            "in the hall it is 0"
        );
        assert_eq!(near(99.0), ["hall"]);
        let points = |p: &&Named| p.place.kind() == "point";
        assert_eq!(names(places.near(Vec3::ZERO, 100.0, points)), ["near"]);
        let view = |eye: Vec3, to: Vec3| names(places.in_view(eye, to.normalize()));
        assert_eq!(view(Vec3::ZERO, Vec3::X), ["far", "hall"]);
        assert_eq!(view(Vec3::ZERO, Vec3::Y), ["near", "hall"]);
        let outside = Vec3::new(-800.0, 0.0, 0.0);
        assert_eq!(view(outside, Vec3::X), ["far", "behind", "near", "hall"]);
        assert_eq!(view(outside, -Vec3::X), [""; 0]);
        assert_eq!(view(outside, Vec3::Z), [""; 0], "beside the hall");
    }

    fn one_of_each() -> Vec<(&'static str, Place)> {
        let at = [10.5, -20.0, 36.03125];
        let spawn = |yaw, team| Place::Spawn { at, yaw, team };
        vec![
            (
                "shop",
                Place::Box {
                    min: [-64.0, 0.0, 0.0],
                    max: [64.0, 128.0, 96.0],
                },
            ),
            ("flag", Place::Point { at, yaw: 90.0 }),
            ("start", spawn(-12.5, PlaceTeam::Ct)),
            ("start", spawn(0.0, PlaceTeam::Both)),
            (
                "lamp",
                Place::Model {
                    at,
                    yaw: 0.0,
                    model: "models/w_c4.mdl".to_string(),
                },
            ),
        ]
    }

    #[test]
    fn what_was_saved_is_there_again() {
        let dir = Folder::new("again");
        let mut places = MapPlaces::default();
        places.load(&dir.0, "De_Dust2").unwrap();
        for (name, place) in one_of_each() {
            places.add(name, place).unwrap();
        }
        let first = places.all()[0].id;
        places
            .set_note(first, "buy here, both teams (10 s)")
            .unwrap();
        for wrong in ["a \"b\"", "no # here", "two\nlines", &"x".repeat(97)] {
            assert!(places.set_note(first, wrong).is_err(), "{wrong}");
        }
        places
            .change(first, "shop", places.all()[0].place.clone())
            .unwrap();
        assert!(places.unsaved());
        assert_eq!(places.save().unwrap(), dir.file("de_dust2"));
        assert!(!places.unsaved());
        let mut again = MapPlaces::default();
        again.load(&dir.0, "de_dust2").unwrap();
        let of = |p: &MapPlaces| -> Vec<Read> {
            let all = p.all().iter();
            all.map(|p| (p.name.clone(), p.note.clone(), p.place.clone()))
                .collect()
        };
        assert_eq!(again.all()[0].note, "buy here, both teams (10 s)");
        assert_eq!(of(&again), of(&places));
        assert_eq!(of(&again).len(), 5);
        assert_eq!(
            again.boxes("shop"),
            [([-64.0, 0.0, 0.0], [64.0, 128.0, 96.0])]
        );
        assert!(again.boxes("flag").is_empty(), "a point is no box");
        again.load(&dir.0, "de_aztec").unwrap();
        assert!(again.all().is_empty(), "another map");
    }

    #[test]
    fn every_change_can_be_noticed() {
        let mut places = MapPlaces::default();
        let mut last = places.revision();
        let mut newer = |p: &MapPlaces| {
            let now = p.revision();
            std::mem::replace(&mut last, now) < now
        };
        let (name, place) = one_of_each().remove(0);
        let id = places.add(name, place.clone()).unwrap();
        assert!(newer(&places));
        places
            .change(id, "spa", place.moved([0.0, 0.0, 8.0]))
            .unwrap();
        assert!(newer(&places));
        assert_eq!(places.boxes("spa")[0].0, [-64.0, 0.0, 8.0]);
        assert!(!places.remove(id + 1));
        assert!(!newer(&places), "nothing happened");
        assert!(places.remove(id));
        assert!(newer(&places));
        assert!(places.change(id, "spa", place).is_err());
    }

    #[test]
    fn a_mistake_names_its_line_and_the_file_stays_as_it_is() {
        let good = "[[box]]\nname = \"a\"\nmin = [0, 0, 0]\nmax = [9, 9, 9] # a comment\n";
        assert_eq!(parse(good).unwrap().len(), 1);
        for (text, line) in [
            ("name = \"a\"", 1),
            ("[[house]]", 1),
            ("[box]", 1),
            ("[[box]]\nname = \"a\"\nmin = [0, 0, 0]", 1),
            ("[[box]]\nname = \"a\"\nmin = [9, 0, 0]\nmax = [0, 9, 9]", 1),
            ("[[point]]\nname = \"a b\"\nat = [0, 0, 0]", 1),
            ("[[point]]\nname = \"a\"\nat = [0, 0]", 3),
            ("[[point]]\nname = \"a\"\nat = [0, 0, nan]", 3),
            ("[[point]]\nname = \"a\"\nat = [0, 0, 99999]", 1),
            ("[[point]]\nname = \"a\"\nname = \"b\"", 3),
            ("[[point]]\nname = \"a\"\nat = [0, 0, 0]\nteam = \"t\"", 1),
            ("[[spawn]]\nname = \"a\"\nat = [0, 0, 0]\nteam = \"x\"", 1),
            (
                "[[model]]\nname = \"a\"\nat = [0, 0, 0]\nmodel = \"../a.mdl\"",
                1,
            ),
            ("[[point]]\nname = \"a\"\nat = here", 3),
        ] {
            let why = parse(text).unwrap_err();
            assert!(why.starts_with(&format!("line {line}: ")), "{text}: {why}");
        }

        let dir = Folder::new("mistake");
        std::fs::write(dir.file("de_dust2"), "[[box]]\nname = 5\n").unwrap();
        let mut places = MapPlaces::default();
        assert!(places.load(&dir.0, "de_dust2").is_err());
        let (name, place) = one_of_each().remove(1);
        places.add(name, place).unwrap();
        let why = places.save().unwrap_err();
        assert!(
            why.contains(": configs/places/de_dust2.toml: line 1: "),
            "{why}"
        );
        let text = std::fs::read_to_string(dir.file("de_dust2")).unwrap();
        assert_eq!(text, "[[box]]\nname = 5\n");
    }

    #[test]
    fn every_custom_map_has_its_own_file() {
        let dir = Folder::new("names");
        for map in [
            "kz_man_everest",
            "surf_ski_2",
            "deathrun_arctic_2010",
            "zm_$2000$",
            "de_dust2_2x2 (final)",
            "kzru_100%=fun^,;`!",
            "bhop_été",
        ] {
            let mut places = MapPlaces::default();
            places.load(&dir.0, map).unwrap();
            places.add("kz_start", one_of_each().remove(0).1).unwrap();
            assert_eq!(places.save().unwrap(), dir.file(map));
            places.load(&dir.0, map).unwrap();
            assert_eq!(places.boxes("kz_start").len(), 1, "{map}");
        }
    }

    #[test]
    fn no_map_name_leaves_the_folder() {
        let dir = Folder::new("outside");
        for map in ["../evil", "a/b", "", "..", "c:evil", "a\\b"] {
            let mut places = MapPlaces::default();
            places.load(&dir.0, map).unwrap();
            assert!(places.save().is_err(), "{map}");
        }
    }

    #[test]
    fn a_map_has_a_limit_of_places() {
        let mut places = MapPlaces::default();
        let (name, place) = one_of_each().remove(1);
        for _ in 0..MAX_PLACES {
            places.add(name, place.clone()).unwrap();
        }
        assert!(places.add(name, place).is_err());
    }
}
