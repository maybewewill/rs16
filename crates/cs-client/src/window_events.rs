//! Window events on their way to egui, with what winit and a playing game leave out.

use std::collections::HashSet;

use egui_winit::EventResponse;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::keyboard::PhysicalKey;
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

/// The keys whose press egui has got.
///
/// A key that is held since before a menu opened only comes as the keyboard's repeat, and egui
/// takes the first one for a press.
#[derive(Debug, Default)]
pub struct HeardKeys(HashSet<PhysicalKey>);

impl HeardKeys {
    /// Takes note of `event`, which egui is about to get. `false` for the repeat of a key whose
    /// press it never got.
    pub fn hear(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::KeyboardInput { event: key, .. } => {
                self.key(key.physical_key, key.state, key.repeat)
            }
            WindowEvent::Focused(_) => {
                self.0.clear();
                true
            }
            _ => true,
        }
    }

    fn key(&mut self, key: PhysicalKey, state: ElementState, repeat: bool) -> bool {
        match (state, repeat) {
            (ElementState::Released, _) => {
                self.0.remove(&key);
                true
            }
            (ElementState::Pressed, true) => self.0.contains(&key),
            (ElementState::Pressed, false) => {
                self.0.insert(key);
                true
            }
        }
    }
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
    fn the_repeat_of_a_key_held_since_before_is_no_press() {
        use winit::keyboard::KeyCode::{Digit4, KeyA};
        let (a, four) = (PhysicalKey::Code(KeyA), PhysicalKey::Code(Digit4));
        let mut keys = HeardKeys::default();
        let (down, up) = (ElementState::Pressed, ElementState::Released);
        assert!(!keys.key(a, down, true), "held since the game had the keys");
        assert!(keys.key(four, down, false) && keys.key(four, down, true));
        assert!(!keys.key(a, down, true));
        assert!(keys.key(a, up, false) && keys.key(a, down, false));
        assert!(keys.key(a, down, true));
        assert!(keys.hear(&WindowEvent::Focused(false)));
        assert!(!keys.key(a, down, true));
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
