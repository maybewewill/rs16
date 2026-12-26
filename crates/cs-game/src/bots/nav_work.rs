//! Makes the navigation mesh of a new map beside the running game: the server does not wait for it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use cs_engine::WorldCollision;
use cs_engine::consts::{FL_MONSTERCLIP, SOLID_BSP};
use cs_pm::pm::consts::CONTENTS_SOLID;

use super::*;

/// Something solid that is not part of the world itself.
struct Brush {
    model: usize,
    origin: Vec3,
    lo: Vec3,
    hi: Vec3,
    /// A door, or something that breaks: the way goes through it.
    opens: bool,
}

/// The solid things of a map as they are now, for another thread.
pub(super) struct StillWorld {
    collision: Arc<WorldCollision>,
    brushes: Vec<Brush>,
    seeds: Vec<Vec3>,
    ladders: Vec<NavLadderHint>,
    zones: Vec<NavZoneHint>,
    /// Nobody waits for the mesh any more: everything is solid now, and the work ends by itself.
    stop: Arc<AtomicBool>,
}

impl StillWorld {
    /// `None` for a map without solid things to walk on (some tests have one).
    pub(super) fn of(eng: &EngineApi<'_>) -> Option<Self> {
        let now = EngineNavWorld(eng);
        let mut brushes = Vec::new();
        for id in eng.entity_ids() {
            let Some(v) = eng.ent(id) else { continue };
            let model = v.model.strip_prefix('*').and_then(|n| n.parse().ok());
            let Some(model) =
                model.filter(|_| v.solid == SOLID_BSP && v.flags & FL_MONSTERCLIP == 0)
            else {
                continue;
            };
            let opens = opens(eng, id);
            brushes.push(Brush {
                model,
                origin: v.origin,
                lo: v.absmin,
                hi: v.absmax,
                opens,
            });
        }
        Some(Self {
            collision: eng.world_collision_arc()?,
            brushes,
            seeds: now.seed_points(),
            ladders: now.ladders(),
            zones: now.zone_hints(),
            stop: Arc::default(),
        })
    }

    fn trace(&self, start: Vec3, end: Vec3, hull: Hull, closed: bool) -> TraceResult {
        if self.stop.load(Ordering::Relaxed) {
            return TraceResult {
                fraction: 0.0,
                end_pos: start,
                plane_normal: Vec3::ZERO,
                all_solid: true,
                start_solid: true,
                hit_sky: false,
                hit_solid: true,
                hitgroup: 0,
            };
        }
        let mut first = self.collision.trace_world(start, end, hull);
        let half = hull.half_extents() + Vec3::ONE;
        let (lo, hi) = (start.min(end) - half, start.max(end) + half);
        for b in &self.brushes {
            let touches = b.lo.cmple(hi).all() && b.hi.cmpge(lo).all();
            if !touches || (b.opens && !closed) {
                continue;
            }
            let hit = self
                .collision
                .trace_model(b.model, b.origin, start, end, hull);
            if hit.fraction < first.fraction || hit.start_solid {
                first = hit;
            }
        }
        first
    }
}

impl NavWorld for StillWorld {
    fn trace_hull(&self, start: Vec3, end: Vec3, hull: Hull) -> TraceResult {
        self.trace(start, end, hull, true)
    }

    fn point_contents(&self, pos: Vec3, hull: Hull) -> i32 {
        if self.stop.load(Ordering::Relaxed) {
            return CONTENTS_SOLID;
        }
        self.collision.point_contents(pos, hull)
    }

    fn seed_points(&self) -> Vec<Vec3> {
        self.seeds.clone()
    }

    fn ladders(&self) -> Vec<NavLadderHint> {
        self.ladders.clone()
    }

    fn zone_hints(&self) -> Vec<NavZoneHint> {
        self.zones.clone()
    }

    fn trace_line_ignore_obstacles(&self, start: Vec3, end: Vec3) -> TraceResult {
        self.trace(start, end, Hull::Point, false)
    }

    fn trace_body(&self, start: Vec3, end: Vec3, hull: Hull) -> TraceResult {
        self.trace(start, end, hull, false)
    }
}

/// The maps whose meshes are being made just now, in this whole program.
#[cfg(feature = "test-hooks")]
static BUSY: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(feature = "test-hooks")]
pub(super) fn makes(map: &str) -> bool {
    BUSY.lock().is_ok_and(|all| all.iter().any(|m| m == map))
}

/// A mesh that is being made.
pub(super) struct NavJob {
    pub(super) map: String,
    done: Receiver<NavMesh>,
    stop: Arc<AtomicBool>,
}

impl Drop for NavJob {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl NavJob {
    /// `None`: it has to be made at once (no thread to be had, or no solid map).
    pub(super) fn start(eng: &EngineApi<'_>, map: &str, cfg: NavGenConfig) -> Option<Self> {
        let world = StillWorld::of(eng)?;
        let stop = world.stop.clone();
        let (send, done) = channel();
        #[cfg(feature = "test-hooks")]
        let name = map.to_string();
        #[cfg(feature = "test-hooks")]
        if let Ok(mut all) = BUSY.lock() {
            all.push(name.clone());
        }
        std::thread::Builder::new()
            .name("bot mesh".to_string())
            .spawn(move || {
                // Nobody waits any more when the map has changed.
                let _ = send.send(generate_nav_mesh(&world, &cfg));
                #[cfg(feature = "test-hooks")]
                if let Ok(mut all) = BUSY.lock()
                    && let Some(i) = all.iter().position(|m| *m == name)
                {
                    all.swap_remove(i);
                }
            })
            .ok()?;
        Some(Self {
            map: map.to_string(),
            done,
            stop,
        })
    }

    /// `Ok(None)`: not ready yet. `Err`: it broke.
    pub(super) fn take(&self) -> Result<Option<NavMesh>, ()> {
        match self.done.try_recv() {
            Ok(mesh) => Ok(Some(mesh)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(()),
        }
    }
}
