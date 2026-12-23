//! Window events on their way to egui, with what winit and a playing game leave out.

use egui_winit::EventResponse;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::window::Window;

/// Whether egui has to hear `event` even while the game has the mouse and the keys.
///
/// The press of a key can close a menu, and the key goes up in the game. Without that egui holds it
/// for pressed and its next press for a repeat.
pub fn always_for_egui(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::KeyboardInput {
            event: KeyEvent {
                state: ElementState::Released,
                ..
            },
            ..
        } | WindowEvent::MouseInput {
            state: ElementState::Released,
            ..
        } | WindowEvent::ModifiersChanged(_)
            | WindowEvent::Focused(_)
    )
}

/// The place where the mouse was last seen over the window.
///
/// winit says nothing about a mouse that comes back to this very place (Alt+Tab without a hand on
/// the mouse), and egui drops every click as long as it knows no place.
#[derive(Debug, Default)]
pub struct LastCursor(Option<WindowEvent>);

impl LastCursor {
    /// Takes note of `event`, also of one that egui does not get.
    pub fn watch(&mut self, event: &WindowEvent) {
        if matches!(event, WindowEvent::CursorMoved { .. }) {
            self.0 = Some(event.clone());
        }
    }

    /// What egui has to hear before `event`. `known` says whether it knows where the mouse is.
    fn before(&self, event: &WindowEvent, known: bool) -> Option<&WindowEvent> {
        let needs_place = matches!(
            event,
            WindowEvent::CursorEntered { .. }
                | WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    ..
                }
        );
        self.0.as_ref().filter(|_| needs_place && !known)
    }

    /// Hands `event` to egui.
    pub fn feed(
        &self,
        state: &mut egui_winit::State,
        window: &Window,
        event: &WindowEvent,
    ) -> EventResponse {
        if let Some(moved) = self.before(event, state.is_pointer_in_window()) {
            let _ = state.on_window_event(window, moved);
        }
        state.on_window_event(window, event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, MouseButton};

    fn button(state: ElementState) -> WindowEvent {
        WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button: MouseButton::Left,
        }
    }

    fn moved(x: f64) -> WindowEvent {
        WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(x, 20.0),
        }
    }

    #[test]
    fn a_mouse_back_at_its_last_place_can_click() {
        let mut cursor = LastCursor::default();
        let press = button(ElementState::Pressed);
        assert_eq!(cursor.before(&press, false), None);

        for x in [5.0, 9.0] {
            cursor.watch(&moved(x));
        }
        cursor.watch(&press);
        let entered = WindowEvent::CursorEntered {
            device_id: DeviceId::dummy(),
        };
        assert_eq!(cursor.before(&entered, false), Some(&moved(9.0)));
        assert_eq!(cursor.before(&press, false), Some(&moved(9.0)));

        // Nothing is repeated for a mouse that egui sees, or for events without a place.
        assert_eq!(cursor.before(&press, true), None);
        assert_eq!(cursor.before(&button(ElementState::Released), false), None);
        assert_eq!(cursor.before(&moved(11.0), false), None);
    }

    #[test]
    fn egui_hears_in_the_game_what_goes_up() {
        assert!(always_for_egui(&button(ElementState::Released)));
        assert!(always_for_egui(&WindowEvent::ModifiersChanged(
            Default::default()
        )));
        assert!(always_for_egui(&WindowEvent::Focused(true)));
        assert!(!always_for_egui(&button(ElementState::Pressed)));
        assert!(!always_for_egui(&moved(1.0)));
    }
}
