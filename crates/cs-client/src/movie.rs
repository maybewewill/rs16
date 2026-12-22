//! `startmovie` / `endmovie`: one picture per frame while a demo plays (hw.dll `0x101a5b00`,
//! `0x101a2d30`, `0x1024f990`). The frame time comes from `host_framerate`, so the pictures
//! are evenly spaced in game time however long they take to write.

use std::path::{Path, PathBuf};

/// The running movie: where the next picture goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Movie {
    name: String,
    /// Number of the next picture. The first is 1.
    next: u32,
}

impl Movie {
    /// `None` when the original refuses the name: it must stay inside the game directory.
    pub fn start(name: &str) -> Option<Self> {
        let refused = name.starts_with('/') || [":", "..", "\\"].iter().any(|s| name.contains(s));
        (!refused).then(|| Self {
            name: name.to_string(),
            next: 1,
        })
    }

    /// The path of the next picture, `<dir>/<name>NNNNN.bmp`.
    pub fn next_path(&mut self, dir: &Path) -> PathBuf {
        let path = dir.join(format!("{}{:05}.bmp", self.name, self.next));
        self.next += 1;
        path
    }
}

/// The frame time `host_framerate` fixes (hw.dll `0x101d43d0`), or `None` when the clock
/// decides. It counts with one player slot or while a demo plays, and it is not capped.
pub fn fixed_frame_seconds(
    host_framerate: f32,
    timescale: f32,
    max_clients: u8,
    demo: bool,
) -> Option<f64> {
    (host_framerate.is_finite() && host_framerate > 0.0 && (max_clients == 1 || demo))
        .then(|| f64::from(timescale * host_framerate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_numbered_from_one_with_five_digits() {
        let mut m = Movie::start("run").unwrap();
        let dir = Path::new("cstrike");
        assert_eq!(m.next_path(dir), dir.join("run00001.bmp"));
        assert_eq!(m.next_path(dir), dir.join("run00002.bmp"));
    }

    #[test]
    fn a_movie_name_cannot_leave_the_game_directory() {
        for bad in ["/run", "c:run", "../run", "a\\run"] {
            assert_eq!(Movie::start(bad), None, "{bad}");
        }
        assert!(Movie::start("clips/run").is_some());
    }

    #[test]
    fn a_fixed_frame_time_needs_one_slot_or_a_demo() {
        assert_eq!(fixed_frame_seconds(0.0, 1.0, 1, true), None);
        assert_eq!(fixed_frame_seconds(0.5, 1.0, 1, false), Some(0.5));
        assert_eq!(fixed_frame_seconds(0.5, 0.5, 32, true), Some(0.25));
        assert_eq!(fixed_frame_seconds(0.5, 1.0, 32, false), None);
        assert_eq!(fixed_frame_seconds(f32::NAN, 1.0, 1, true), None);
    }
}
