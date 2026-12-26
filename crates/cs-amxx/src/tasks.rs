//! `set_task`.

use crate::natives::AmxxNativeDispatch;
use crate::natives_modules::parse_amxx_flags;
use crate::table::NativeFn;
use crate::vm::{AmxError, PawnVm};

const REPEAT: i32 = 1;
const LOOP: i32 = 1 << 1;
const AFTER_START: i32 = 1 << 2;
const BEFORE_END: i32 = 1 << 3;

const SHORTEST: f32 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq)]
enum When {
    At(f64),
    /// So long after the map started.
    AfterStart,
    /// So long before `mp_timelimit` ends the map.
    BeforeEnd,
}

#[derive(Debug, Clone)]
pub(crate) struct Task {
    pub(crate) handle: i32,
    pub(crate) plugin: usize,
    pub(crate) id: i32,
    pub(crate) callback: String,
    pub(crate) params: Vec<i32>,
    base: f64,
    when: When,
    /// Calls that are left; `None`: for ever.
    left: Option<i32>,
    pub(crate) running: bool,
}

impl Task {
    pub(crate) fn is_due(&self, now: f64, time_left: Option<f64>) -> bool {
        match self.when {
            When::At(time) => time <= now,
            When::AfterStart => now + 1.0 >= self.base,
            When::BeforeEnd => time_left.is_some_and(|t| t - 1.0 <= self.base),
        }
    }

    /// The task as it stays behind one call, if it does.
    pub(crate) fn next(&self) -> Option<Self> {
        let left = match self.left {
            Some(..=1) => return None,
            left => left.map(|n| n - 1),
        };
        let when = match self.when {
            When::At(time) => When::At(time + self.base),
            other => other,
        };
        Some(Self {
            left,
            when,
            running: false,
            ..self.clone()
        })
    }

    /// `a` with no repeats is a task that never calls.
    pub(crate) fn calls(&self) -> bool {
        self.left != Some(0)
    }
}

fn set_task(d: &mut AmxxNativeDispatch<'_, '_>, vm: &PawnVm, p: i32) -> Result<i32, AmxError> {
    let callback = vm.param_string(p, 2)?;
    if vm.find_public(&callback).is_none() {
        let plugin = &d.state.plugin_metas[d.plugin_idx].file_name;
        let text =
            format!("Function is not present (function \"{callback}\") (plugin \"{plugin}\")");
        return Err(AmxError::Native(text));
    }
    let base = f64::from(vm.param_f32(p, 1)?.max(SHORTEST));
    let params = match vm.param_or(p, 5, 0)? {
        n @ 1.. => {
            let from = vm.param(p, 4)?;
            (0..n)
                .map(|i| vm.read_cell(from + i * 4))
                .collect::<Result<_, _>>()?
        }
        _ => Vec::new(),
    };
    let flags = match vm.param_count(p)? {
        0..=5 => 0,
        _ => parse_amxx_flags(&vm.param_string(p, 6)?),
    };
    let left = match flags {
        f if f & REPEAT != 0 => Some(vm.param_or(p, 7, 0)?).filter(|&n| n != -1),
        f if f & LOOP != 0 => None,
        _ => Some(1),
    };
    let when = match flags {
        f if f & AFTER_START != 0 => When::AfterStart,
        f if f & BEFORE_END != 0 => When::BeforeEnd,
        _ => When::At(d.eng.clock() + base),
    };
    let handle = d.state.next_task_handle;
    d.state.next_task_handle += 1;
    d.state.tasks.push(Task {
        handle,
        plugin: d.plugin_idx,
        id: vm.param_or(p, 3, 0)?,
        callback,
        params,
        base,
        when,
        left,
        running: false,
    });
    Ok(1)
}

/// The tasks two arguments mean: an id, and whether those of other plugins count too.
fn asked(
    d: &AmxxNativeDispatch<'_, '_>,
    vm: &PawnVm,
    p: i32,
    outside: usize,
) -> Result<impl Fn(&Task) -> bool + use<>, AmxError> {
    let (id, all, own) = (
        vm.param_or(p, 1, 0)?,
        vm.param_or(p, outside, 0)? != 0,
        d.plugin_idx,
    );
    Ok(move |t: &Task| t.id == id && (all || t.plugin == own))
}

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("set_task", |d, vm, p| set_task(d, vm, p)),
    ("remove_task", |d, vm, p| {
        let asked = asked(d, vm, p, 2)?;
        let before = d.state.tasks.len();
        d.state.tasks.retain(|t| !asked(t));
        Ok((before - d.state.tasks.len()) as i32)
    }),
    ("task_exists", |d, vm, p| {
        let asked = asked(d, vm, p, 2)?;
        Ok(i32::from(d.state.tasks.iter().any(asked)))
    }),
    ("change_task", |d, vm, p| {
        let asked = asked(d, vm, p, 3)?;
        let base = match vm.param_count(p)? {
            0 | 1 => 1.0,
            _ => f64::from(vm.param_f32(p, 2)?),
        };
        let now = d.eng.clock();
        let mut n = 0;
        for t in d.state.tasks.iter_mut().filter(|t| asked(t)) {
            t.base = base;
            // A running task counts its next call from this one.
            if matches!(t.when, When::At(_)) && !t.running {
                t.when = When::At(now + base);
            }
            n += 1;
        }
        Ok(n)
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn task(when: When, left: Option<i32>) -> Task {
        Task {
            handle: 1,
            plugin: 0,
            id: 0,
            callback: String::new(),
            params: Vec::new(),
            base: 5.0,
            when,
            left,
            running: false,
        }
    }

    #[test]
    fn repeats_count_down_and_loops_stay() {
        let t = task(When::At(5.0), Some(2)).next().unwrap();
        assert_eq!((t.when, t.left), (When::At(10.0), Some(1)));
        assert!(t.next().is_none());
        assert!(task(When::At(5.0), None).next().is_some());
        assert!(!task(When::At(5.0), Some(0)).calls());
    }

    #[test]
    fn times_of_the_map() {
        assert!(!task(When::AfterStart, Some(1)).is_due(3.9, None));
        assert!(task(When::AfterStart, Some(1)).is_due(4.0, None));
        assert!(!task(When::BeforeEnd, Some(1)).is_due(0.0, None));
        assert!(!task(When::BeforeEnd, Some(1)).is_due(0.0, Some(6.5)));
        assert!(task(When::BeforeEnd, Some(1)).is_due(0.0, Some(6.0)));
    }
}
