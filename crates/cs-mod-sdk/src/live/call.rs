//! Functions of the module that the server calls back: what a live call gets where the guide says
//! `func`.

use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeMap;

use cs_mod_api::LiveValue;

use super::{Answer, FromLive};
use crate::bridge::HostBridge;
use crate::player::Player;

/// This was the last call: the function is not needed any more.
const LAST: i32 = 1;
/// Only forget the function.
const DROP: i32 = 2;

/// What a function can give back to the server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Reply {
    #[default]
    Nothing,
    Yes,
    No,
    /// The reason for a no, which the player gets to read.
    Text(String),
}

impl From<()> for Reply {
    fn from((): ()) -> Self {
        Self::Nothing
    }
}

impl From<bool> for Reply {
    fn from(yes: bool) -> Self {
        if yes { Self::Yes } else { Self::No }
    }
}

impl From<String> for Reply {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&str> for Reply {
    fn from(text: &str) -> Self {
        Self::Text(text.to_string())
    }
}

/// The arguments of the call, read from front to back.
pub struct Args(std::vec::IntoIter<LiveValue>);

impl Args {
    pub fn take<T: FromLive>(&mut self) -> Option<T> {
        T::from_live(self.0.next()?)
    }

    /// The player that comes first in most calls.
    pub fn player(&mut self) -> Player {
        self.take().unwrap_or(Player::new(0))
    }
}

type Func<H> = Box<dyn FnMut(&mut H, &mut Args) -> Reply>;

/// The last number, and by their numbers the `Func`s of the one bridge the module has.
type Funcs = (i32, BTreeMap<i32, Box<dyn Any>>);

thread_local! {
    static FUNCS: RefCell<Funcs> = const { RefCell::new((0, BTreeMap::new())) };
}

/// The live call `name` with `func` in the place `at` of the arguments. The answer is what the
/// server says, or the number of the function when it says nothing.
pub fn with_func<H: HostBridge>(
    host: &mut H,
    name: &str,
    mut args: Vec<LiveValue>,
    at: usize,
    func: impl FnMut(&mut H, &mut Args) -> Reply + 'static,
) -> Answer<LiveValue> {
    let func: Func<H> = Box::new(func);
    let id = FUNCS.with_borrow_mut(|(last, all)| {
        *last += 1;
        all.insert(*last, Box::new(func));
        *last
    });
    args.insert(at, id.into());
    match host.live(name, &args) {
        Ok(LiveValue::None) => Ok(id.into()),
        Ok(value) => Ok(value),
        Err(why) => {
            FUNCS.with_borrow_mut(|(_, all)| all.remove(&id));
            Err(why)
        }
    }
}

/// What `cs_mod_call` does; `args` are the bytes from `live_result`.
pub fn call_back<H: HostBridge>(host: &mut H, id: i32, flags: i32, args: &[u8]) -> i32 {
    // It is out of the table while it runs, for it may make others.
    let func = FUNCS.with_borrow_mut(|(_, all)| all.remove(&id));
    let Some(mut func) = func.filter(|_| flags & DROP == 0) else {
        return 0;
    };
    let args = LiveValue::decode_all(args).unwrap_or_default();
    let reply = func
        .downcast_mut::<Func<H>>()
        .map(|func| func(host, &mut Args(args.into_iter())));
    if flags & LAST == 0 {
        FUNCS.with_borrow_mut(|(_, all)| all.insert(id, func));
    }
    match reply.unwrap_or_default() {
        Reply::Nothing => 0,
        Reply::Yes => 1,
        Reply::No => 2,
        Reply::Text(text) => {
            host.hook_set_override_str(&text);
            3
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MockHostBridge;

    #[test]
    fn a_function_is_called_until_the_server_drops_it() {
        let mut host = MockHostBridge::default();
        let mut count = 0;
        let id = with_func(&mut host, "any", vec![1.into()], 1, move |_, args| {
            count += args.take::<i32>().unwrap();
            format!("{count}").into()
        });
        let Ok(LiveValue::Int(id)) = id else {
            panic!("{id:?}")
        };
        let sent = &host.live_calls[0];
        assert_eq!(sent.1, [LiveValue::Int(1), LiveValue::Int(id)]);
        let id = id as i32;
        let mut five = Vec::new();
        LiveValue::Int(5).encode(&mut five);
        assert_eq!(call_back(&mut host, id, 0, &five), 3);
        assert_eq!(call_back(&mut host, id, LAST, &five), 3);
        assert_eq!(host.override_str.as_deref(), Some("10"));
        assert_eq!(call_back(&mut host, id, 0, &five), 0);
    }
}
