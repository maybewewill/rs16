//! HUD texts: `set_hudmessage` and friends, automatic channels and `CreateHudSyncObj`.

use crate::natives::{AmxxNativeDispatch, HudMessageStyle};
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

/// The four channels of a client: when each was used last, and by which sync object.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HudChannels {
    used: [f64; 4],
    object: [i32; 4],
}

impl HudChannels {
    /// The channel (1-4) that was used longest ago.
    fn oldest(&self) -> i8 {
        let mut low = 0;
        for i in 1..4 {
            if self.used[i] < self.used[low] {
                low = i;
            }
        }
        low as i8 + 1
    }
}

/// `UTIL_SplitHudMessage`: a break at the last space before column 69.
fn split(text: &str) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    let (mut column, mut space) = (0, None);
    for &c in text.as_bytes() {
        if out.len() >= 480 {
            break;
        }
        match c {
            b' ' => space = Some(out.len()),
            b'\n' => (column, space) = (0, None),
            _ => {}
        }
        out.push(c);
        column += 1;
        if column == 69 {
            match space.take() {
                Some(at) => {
                    out[at] = b'\n';
                    column = out.len() - at - 1;
                }
                None => {
                    out.push(b'\n');
                    column = 0;
                }
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl AmxxNativeDispatch<'_, '_> {
    fn style(&self, vm: &PawnVm, p: i32, dhud: bool) -> Result<HudMessageStyle, AmxError> {
        let float = |i, or: f32| -> Result<f32, AmxError> {
            Ok(f32::from_bits(
                vm.param_or(p, i, or.to_bits() as i32)? as u32
            ))
        };
        let byte = |i, or| Ok::<_, AmxError>(vm.param_or(p, i, or)?.clamp(0, 255) as u8);
        Ok(HudMessageStyle {
            r: byte(1, 200)?,
            g: byte(2, 100)?,
            b: byte(3, 0)?,
            x: float(4, -1.0)?,
            y: float(5, 0.35)?,
            effects: byte(6, 0)?,
            fxtime: float(7, 6.0)?,
            holdtime: float(8, 12.0)?,
            fadein: float(9, 0.1)?,
            fadeout: float(10, 0.2)?,
            channel: if dhud {
                -1
            } else {
                vm.param_or(p, 11, -1)?.clamp(-1, 4) as i8
            },
            dhud,
        })
    }

    fn show(&mut self, slot: u8, mut style: HudMessageStyle, text: &str, object: i32) {
        if !style.dhud {
            let channels = &mut self.state.hud_channels[usize::from(slot)];
            if style.channel < 1 {
                style.channel = channels.oldest();
            }
            let i = style.channel as usize - 1;
            channels.used[i] = self.eng.clock();
            channels.object[i] = object;
        }
        let text = if style.dhud {
            text.to_string()
        } else {
            split(text)
        };
        self.hooks
            .send_hud_message(Some(slot), self.eng, &style, &text);
    }

    fn show_all(&mut self, vm: &PawnVm, p: i32, dhud: bool) -> Res {
        let style = if dhud {
            self.state.dhud_style
        } else {
            self.state.hud_style
        };
        let mut len = 0;
        for slot in self.targets(vm, p, 1)? {
            let text = self.state.format_str(vm, p, 2, 3, Some(slot))?;
            len = text.len();
            self.show(slot, style, &text, 0);
        }
        Ok(len as i32)
    }

    /// Wipes what the sync object still shows.
    fn clear_sync(&mut self, slot: u8, object: i32) {
        let channels = &self.state.hud_channels[usize::from(slot)];
        if let Some(i) = channels.object.iter().position(|&o| o == object) {
            let style = HudMessageStyle {
                channel: i as i8 + 1,
                ..HudMessageStyle::default()
            };
            self.hooks
                .send_hud_message(Some(slot), self.eng, &style, " ");
            self.state.hud_channels[usize::from(slot)].object[i] = 0;
        }
    }

    fn sync_object(&self, vm: &PawnVm, p: i32) -> Res {
        let object = vm.param(p, 2)?;
        if object < 1 || object > self.state.hud_objects {
            return Err(AmxError::Native(format!(
                "HudSyncObject {object} is invalid"
            )));
        }
        Ok(object)
    }
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("set_hudmessage", |d, vm, p| {
        d.state.hud_style = d.style(vm, p, false)?;
        Ok(1)
    }),
    ("set_dhudmessage", |d, vm, p| {
        d.state.dhud_style = d.style(vm, p, true)?;
        Ok(1)
    }),
    ("show_hudmessage", |d, vm, p| d.show_all(vm, p, false)),
    ("show_dhudmessage", |d, vm, p| d.show_all(vm, p, true)),
    ("next_hudchannel", |d, vm, p| {
        let slot = d.player(vm, p, 1)?;
        Ok(i32::from(d.state.hud_channels[usize::from(slot)].oldest()))
    }),
    ("CreateHudSyncObj", |d, _, _| {
        d.state.hud_objects += 1;
        Ok(d.state.hud_objects)
    }),
    ("ShowSyncHudMsg", |d, vm, p| {
        let object = d.sync_object(vm, p)?;
        let mut len = 0;
        for slot in d.targets(vm, p, 1)? {
            let text = d.state.format_str(vm, p, 3, 4, Some(slot))?;
            len = text.len();
            d.clear_sync(slot, object);
            let style = HudMessageStyle {
                channel: -1,
                ..d.state.hud_style
            };
            d.show(slot, style, &text, object);
        }
        Ok(len as i32)
    }),
    ("ClearSyncHud", |d, vm, p| {
        let object = d.sync_object(vm, p)?;
        for slot in d.targets(vm, p, 1)? {
            d.clear_sync(slot, object);
        }
        Ok(1)
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_break_at_a_space() {
        let text = format!("{} {}", "a".repeat(40), "b".repeat(40));
        assert_eq!(
            split(&text),
            format!("{}\n{}", "a".repeat(40), "b".repeat(40))
        );
        assert_eq!(split(&"c".repeat(70)), format!("{}\nc", "c".repeat(69)));
        assert_eq!(split("short\nlines"), "short\nlines");
    }

    #[test]
    fn channels_take_turns() {
        let mut c = HudChannels::default();
        for (time, want) in (1..=5).zip([1, 2, 3, 4, 1]) {
            let channel = c.oldest();
            assert_eq!(channel, want);
            c.used[channel as usize - 1] = f64::from(time);
        }
    }
}
