//! Mouse look from the Windows cursor, the retail `m_rawinput 0` (`client.dll` `0x10035f30`,
//! `0x10036440`, `0x10036820`): the motion of a frame is how far the cursor moved from the window
//! centre, in whole pixels, so the pointer speed and acceleration set in Windows apply.
//!
//! winit's cursor grab cannot be used with it: with a hidden cursor winit clips it to a single
//! pixel, and it would never move. This module confines the cursor to the window itself.
//!
//! On a display scaled above 100% the counts are physical pixels; retail, which is not DPI aware,
//! sees the coarser scaled ones.

/// The operating system calls, replaced by a fake in the tests.
pub trait CursorOs {
    fn position(&mut self) -> Option<(i32, i32)>;
    /// `false` when the cursor did not move there.
    fn set_position(&mut self, pos: (i32, i32)) -> bool;
    /// Keeps the cursor inside `area`. Called every frame, because winit drops a clip rectangle
    /// it did not set itself whenever it refreshes the cursor.
    fn confine(&mut self, area: ClientArea);
    /// Undoes [`CursorOs::confine`]; does nothing when the cursor is not confined.
    fn unconfine(&mut self);
}

/// The client area of the window in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientArea {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl ClientArea {
    fn centre(self) -> (i32, i32) {
        (self.left + self.width / 2, self.top + self.height / 2)
    }

    /// How far the cursor may go from the centre before it is put back between two frames
    /// (`hw.dll` `0x102240d0`). In a window below 640x480 the original's 200 are too close to the
    /// edge or beyond it, and the cursor would stop there.
    fn recentre_radius(self) -> i32 {
        if self.height < 603 {
            200.min(self.height.min(self.width) * 5 / 12)
        } else {
            self.height / 3
        }
    }
}

pub struct CursorLook {
    os: Box<dyn CursorOs>,
    /// The window while the cursor is captured.
    area: Option<ClientArea>,
    /// Where the cursor was left: the centre, unless Windows refused to move it there.
    origin: (i32, i32),
    /// Motion read between two samples.
    accumulated: (i32, i32),
}

impl CursorLook {
    #[cfg(any(windows, test))]
    pub fn new(os: Box<dyn CursorOs>) -> Self {
        Self {
            os,
            area: None,
            origin: (0, 0),
            accumulated: (0, 0),
        }
    }

    pub fn is_captured(&self) -> bool {
        self.area.is_some()
    }

    /// Called every frame the game owns the mouse, with the current window. The first call
    /// centres the cursor, so the first sample is zero.
    pub fn hold(&mut self, area: ClientArea, confine: bool) {
        let first = self.area.replace(area).is_none();
        if confine {
            self.os.confine(area);
        } else {
            self.os.unconfine();
        }
        if first {
            self.accumulated = (0, 0);
            let pos = self.os.position().unwrap_or(area.centre());
            self.recentre(area, pos);
        }
    }

    pub fn release(&mut self) {
        if self.area.take().is_some() {
            self.os.unconfine();
        }
    }

    /// The motion since the last sample, once per frame.
    pub fn sample(&mut self) -> (i32, i32) {
        let Some(area) = self.area else {
            return (0, 0);
        };
        let mut delta = std::mem::take(&mut self.accumulated);
        if let Some(pos) = self.os.position() {
            delta.0 += pos.0 - self.origin.0;
            delta.1 += pos.1 - self.origin.1;
            // Also when `take_motion` had all of the motion and left the cursor on its way.
            if delta != (0, 0) || pos != area.centre() {
                self.recentre(area, pos);
            } else {
                self.origin = pos;
            }
        }
        delta
    }

    /// The motion since the last sample, in the middle of a frame: the cursor stays where it is.
    pub fn take_motion(&mut self) -> (i32, i32) {
        if self.area.is_none() {
            return (0, 0);
        }
        let mut delta = std::mem::take(&mut self.accumulated);
        if let Some(pos) = self.os.position() {
            delta.0 += pos.0 - self.origin.0;
            delta.1 += pos.1 - self.origin.1;
            self.origin = pos;
        }
        delta
    }

    /// Called between frames. Far from the centre the motion is banked and the cursor put back,
    /// so a fast flick does not stop at the window edge.
    pub fn recentre_when_far(&mut self) {
        let Some(area) = self.area else {
            return;
        };
        let Some(pos) = self.os.position() else {
            return;
        };
        let centre = area.centre();
        let dx = f64::from(pos.0 - centre.0);
        let dy = f64::from(pos.1 - centre.1);
        if dx.hypot(dy) > f64::from(area.recentre_radius()) {
            self.accumulate(area, pos);
        }
    }

    fn accumulate(&mut self, area: ClientArea, pos: (i32, i32)) {
        self.accumulated.0 += pos.0 - self.origin.0;
        self.accumulated.1 += pos.1 - self.origin.1;
        self.recentre(area, pos);
    }

    fn recentre(&mut self, area: ClientArea, pos: (i32, i32)) {
        let centre = area.centre();
        self.origin = if self.os.set_position(centre) {
            centre
        } else {
            pos
        };
    }
}

impl Drop for CursorLook {
    fn drop(&mut self) {
        self.release();
    }
}

/// The cursor of this machine. `None` outside Windows, where the mouse is always read raw, and
/// in the tests, which must not move the cursor of the person running them.
pub fn system_cursor() -> Option<CursorLook> {
    #[cfg(all(windows, not(test)))]
    {
        Some(CursorLook::new(Box::new(win32::Win32Cursor::default())))
    }
    #[cfg(not(all(windows, not(test))))]
    {
        None
    }
}

#[cfg(all(windows, not(test)))]
mod win32 {
    use winsafe::{ClipCursor, GetClipCursor, GetCursorPos, RECT, SetCursorPos};

    use super::{ClientArea, CursorOs};

    #[derive(Default)]
    pub struct Win32Cursor {
        /// The rectangle asked for, and what Windows made of it (it cuts it to the desktop).
        clip: Option<(RECT, RECT)>,
    }

    impl CursorOs for Win32Cursor {
        fn position(&mut self) -> Option<(i32, i32)> {
            GetCursorPos().ok().map(|p| (p.x, p.y))
        }

        fn set_position(&mut self, (x, y): (i32, i32)) -> bool {
            SetCursorPos(x, y).is_ok()
        }

        fn confine(&mut self, area: ClientArea) {
            let want = RECT {
                left: area.left,
                top: area.top,
                right: area.left + area.width,
                bottom: area.top + area.height,
            };
            // Setting the clip queues a mouse message, so only when it is not in place.
            let active = GetClipCursor().ok();
            if let (Some((asked, got)), Some(active)) = (self.clip, active)
                && asked == want
                && got == active
            {
                return;
            }
            self.clip = ClipCursor(Some(&want))
                .and_then(|()| GetClipCursor())
                .ok()
                .map(|got| (want, got));
        }

        fn unconfine(&mut self) {
            if self.clip.take().is_some() {
                let _ = ClipCursor(None);
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[derive(Default)]
    pub struct FakeState {
        pub pos: (i32, i32),
        pub clip: Option<ClientArea>,
        pub refuse_moves: bool,
    }

    /// A desktop whose cursor the test moves.
    #[derive(Clone, Default)]
    pub struct FakeCursor(pub Rc<RefCell<FakeState>>);

    impl FakeCursor {
        pub fn push(&self, dx: i32, dy: i32) {
            let mut s = self.0.borrow_mut();
            s.pos.0 += dx;
            s.pos.1 += dy;
            // As Windows does it.
            if let Some(area) = s.clip {
                let (right, bottom) = (area.left + area.width - 1, area.top + area.height - 1);
                s.pos.0 = s.pos.0.clamp(area.left, right);
                s.pos.1 = s.pos.1.clamp(area.top, bottom);
            }
        }
    }

    impl CursorOs for FakeCursor {
        fn position(&mut self) -> Option<(i32, i32)> {
            Some(self.0.borrow().pos)
        }
        fn set_position(&mut self, pos: (i32, i32)) -> bool {
            let mut s = self.0.borrow_mut();
            if !s.refuse_moves {
                s.pos = pos;
            }
            !s.refuse_moves
        }
        fn confine(&mut self, area: ClientArea) {
            self.0.borrow_mut().clip = Some(area);
        }
        fn unconfine(&mut self) {
            self.0.borrow_mut().clip = None;
        }
    }

    pub const AREA: ClientArea = ClientArea {
        left: 100,
        top: 50,
        width: 1281,
        height: 721,
    };
    const CENTRE: (i32, i32) = (740, 410);

    fn held() -> (FakeCursor, CursorLook) {
        let os = FakeCursor::default();
        os.push(9, 9);
        let mut look = CursorLook::new(Box::new(os.clone()));
        look.hold(AREA, true);
        (os, look)
    }

    #[test]
    fn samples_add_up_to_the_motion_and_leave_the_cursor_centred() {
        let (os, mut look) = held();
        assert_eq!(os.0.borrow().pos, CENTRE, "integer halves");
        assert_eq!(look.sample(), (0, 0), "taking the mouse is not motion");

        os.push(5, 0);
        assert_eq!(look.sample(), (5, 0));
        assert_eq!(look.sample(), (0, 0));
        os.push(-3, 2);
        let pos = os.0.borrow().pos;
        look.accumulate(AREA, pos);
        assert_eq!(os.0.borrow().pos, CENTRE);
        os.push(1, 1);
        assert_eq!(look.sample(), (-2, 3));
        assert_eq!(os.0.borrow().pos, CENTRE);
    }

    #[test]
    fn motion_taken_within_a_frame_leaves_the_cursor_alone_and_counts_once() {
        let (os, mut look) = held();
        os.push(7, -2);
        let pos = os.0.borrow().pos;
        assert_eq!(look.take_motion(), (7, -2));
        assert_eq!(os.0.borrow().pos, pos);
        assert_eq!(look.take_motion(), (0, 0));
        os.push(1, 0);
        assert_eq!(look.sample(), (1, 0));
        assert_eq!(os.0.borrow().pos, CENTRE);
        // Nothing new, but the cursor is not left where it went.
        os.push(0, 9);
        assert_eq!(look.take_motion(), (0, 9));
        assert_eq!(look.sample(), (0, 0));
        assert_eq!(os.0.borrow().pos, CENTRE);
        look.release();
        os.push(5, 5);
        assert_eq!(look.take_motion(), (0, 0));
    }

    #[test]
    fn a_flick_past_the_radius_is_banked_without_loss() {
        let (os, mut look) = held();
        // 721 / 3 = 240 pixels: at the radius nothing happens, past it the cursor goes back.
        os.push(240, 0);
        look.recentre_when_far();
        assert_eq!(os.0.borrow().pos, (CENTRE.0 + 240, CENTRE.1));
        os.push(1, 0);
        look.recentre_when_far();
        assert_eq!(os.0.borrow().pos, CENTRE);
        os.push(300, -10);
        look.recentre_when_far();
        look.recentre_when_far();
        os.push(2, 0);
        assert_eq!(look.sample(), (543, -10));

        let small = ClientArea {
            height: 602,
            ..AREA
        };
        assert_eq!(small.recentre_radius(), 200);
        assert_eq!(
            ClientArea {
                height: 603,
                ..AREA
            }
            .recentre_radius(),
            201
        );
    }

    #[test]
    fn a_moved_window_or_a_refused_move_is_not_motion() {
        let (os, mut look) = held();
        look.hold(
            ClientArea {
                left: 300,
                top: 0,
                ..AREA
            },
            true,
        );
        assert_eq!(look.sample(), (0, 0));

        os.0.borrow_mut().refuse_moves = true;
        os.push(4, 0);
        assert_eq!(look.sample(), (4, 0));
        assert_eq!(look.sample(), (0, 0), "the same motion counts once");
    }

    #[test]
    fn the_cursor_is_confined_only_while_held() {
        let (os, mut look) = held();
        assert_eq!(os.0.borrow().clip, Some(AREA));
        // winit dropped the clip: the next frame puts it back.
        os.0.borrow_mut().clip = None;
        look.hold(AREA, true);
        assert_eq!(os.0.borrow().clip, Some(AREA));
        // `-nomousegrab` / `cl_mousegrab 0`.
        look.hold(AREA, false);
        assert_eq!(os.0.borrow().clip, None);
        look.hold(AREA, true);
        os.push(7, 0);
        look.release();
        assert_eq!(os.0.borrow().clip, None);
        assert_eq!(look.sample(), (0, 0));
        // Motion from before the release does not come back.
        look.hold(AREA, true);
        assert_eq!(look.sample(), (0, 0));
        drop(look);
        assert_eq!(os.0.borrow().clip, None);
    }
}
