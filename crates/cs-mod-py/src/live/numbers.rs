//! Files of numbers: `mod.read_binary("maps.dat", "i16")`.

use super::*;

pub(super) const TOPIC: Topic = Topic {
    custom: &[
        ("read_binary", |vm, args, kwargs, host| {
            read(vm, "read_binary", "file_bytes", args, kwargs, host)
        }),
        ("read_game_binary", |vm, args, kwargs, host| {
            read(
                vm,
                "read_game_binary",
                "game_file_bytes",
                args,
                kwargs,
                host,
            )
        }),
        ("write_binary", write),
    ],
    ..Topic::EMPTY
};

/// The most numbers that are read at once.
const MOST: usize = 65_536;

/// What a number is in the file, all with the small end first.
#[derive(Clone, Copy)]
struct Kind {
    name: &'static str,
    size: usize,
    /// The least and the largest whole number; none for `f32`.
    range: Option<(i64, i64)>,
}

const KINDS: [Kind; 7] = [
    whole("u8", 1, 0, u8::MAX as i64),
    whole("i8", 1, i8::MIN as i64, i8::MAX as i64),
    whole("u16", 2, 0, u16::MAX as i64),
    whole("i16", 2, i16::MIN as i64, i16::MAX as i64),
    whole("u32", 4, 0, u32::MAX as i64),
    whole("i32", 4, i32::MIN as i64, i32::MAX as i64),
    Kind {
        name: "f32",
        size: 4,
        range: None,
    },
];

const fn whole(name: &'static str, size: usize, least: i64, most: i64) -> Kind {
    Kind {
        name,
        size,
        range: Some((least, most)),
    }
}

impl Kind {
    fn read(self, bytes: &[u8]) -> PyVal {
        let mut word = [0; 4];
        word[..self.size].copy_from_slice(bytes);
        let Some((least, _)) = self.range else {
            return PyVal::Float(f32::from_le_bytes(word).into());
        };
        let free = 32 - 8 * self.size as u32;
        let word = u32::from_le_bytes(word) << free;
        PyVal::Int(match least < 0 {
            true => (word as i32 >> free).into(),
            false => (word >> free).into(),
        })
    }

    /// Puts a number behind `out`; false if it does not fit.
    fn write(self, number: &PyVal, out: &mut Vec<u8>) -> bool {
        let word = match (self.range, number) {
            (None, number) => number.as_float().map(|x| (x as f32).to_le_bytes()),
            (Some((least, most)), PyVal::Int(x)) if (least..=most).contains(x) => {
                Some((*x as i32).to_le_bytes())
            }
            _ => None,
        };
        out.extend_from_slice(word.as_ref().map_or(&[], |word| &word[..self.size]));
        word.is_some()
    }
}

fn kind_of(vm: &PyVm, function: &str, kind: &PyVal) -> Result<Kind, PyError> {
    let name = match kind {
        PyVal::None => "u8",
        PyVal::Str(name) => name,
        _ => "",
    };
    KINDS.into_iter().find(|k| k.name == name).ok_or_else(|| {
        let names = KINDS.map(|k| k.name).join(", ");
        vm.runtime_err("ValueError", format!("{function}: the kinds are {names}"))
    })
}

fn read(
    vm: &mut PyVm,
    function: &str,
    live: &str,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    let names = ["path", "kind", "at", "count"];
    let [path, kind, at, count] = take(vm, function, names, args, kwargs)?;
    let kind = kind_of(vm, function, &kind)?;
    let wanted = match &count {
        PyVal::None => None,
        count => {
            let count = count.as_int().and_then(|n| usize::try_from(n).ok());
            Some(count.filter(|n| *n <= MOST).ok_or_else(|| {
                let why = format!("{function}: count is a number from 0 to {MOST}");
                vm.runtime_err("ValueError", why)
            })?)
        }
    };
    // One more than allowed tells that there are too many.
    let bytes = wanted.unwrap_or(MOST + 1) * kind.size;
    let call_args = [
        to_live(vm, &path)?,
        to_live(vm, &at)?,
        LiveValue::Int(bytes as i64),
    ];
    let LiveValue::Bytes(bytes) = call(vm, host, live, &call_args)? else {
        return Ok(PyVal::None);
    };
    let numbers = bytes.chunks_exact(kind.size);
    if numbers.len() > MOST {
        let why = format!("{function}: at most {MOST} numbers at once, read on with `at`");
        return Err(vm.runtime_err("ValueError", why));
    }
    let numbers = numbers.map(|bytes| kind.read(bytes)).collect();
    Ok(PyVal::Handle(vm.alloc(HeapObj::List(numbers))?))
}

fn write(
    vm: &mut PyVm,
    args: Vec<PyVal>,
    kwargs: BTreeMap<String, PyVal>,
    host: Option<&mut HostBridge<'_>>,
) -> Result<PyVal, PyError> {
    const OF: &str = "write_binary";
    let names = ["path", "numbers", "kind", "append"];
    let [path, numbers, kind, append] = take(vm, OF, names, args, kwargs)?;
    let kind = kind_of(vm, OF, &kind)?;
    let numbers = vm.to_vec(&numbers)?;
    let mut bytes = Vec::with_capacity(numbers.len() * kind.size);
    for number in &numbers {
        if !kind.write(number, &mut bytes) {
            let why = format!(
                "{OF}: {} does not fit into {}",
                vm.val_to_str(number),
                kind.name
            );
            return Err(vm.runtime_err("ValueError", why));
        }
    }
    let call_args = [
        to_live(vm, &path)?,
        LiveValue::Bytes(bytes),
        LiveValue::Int(
            (!matches!(append, PyVal::None | PyVal::Bool(false) | PyVal::Int(0))).into(),
        ),
    ];
    call(vm, host, "file_put_bytes", &call_args)?;
    Ok(PyVal::None)
}
