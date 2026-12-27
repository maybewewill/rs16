//! `import`, and the modules of Python that are written in Rust.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::bigint::BigInt;
use crate::builtins::{ANY, Args, NAMES, Native, func};
use crate::code::{Code, Globals};
use crate::error::PyError;
use crate::number::Num;
use crate::value::{HeapObj, Name, NativeObjKind, PyVal};
use crate::vm::{Host, Lib, MAX_CALL_DEPTH, MAX_NATIVE_DEPTH, PyVm, Res};

/// The modules that are written in Python, see the files.
const IN_PYTHON: &[(&str, &str)] = &[
    ("abc", include_str!("lib/abc.py")),
    ("bisect", include_str!("lib/bisect.py")),
    ("collections", include_str!("lib/collections.py")),
    ("collections.abc", include_str!("lib/collections_abc.py")),
    ("contextlib", include_str!("lib/contextlib.py")),
    ("copy", include_str!("lib/copy.py")),
    ("dataclasses", include_str!("lib/dataclasses.py")),
    ("datetime", include_str!("lib/datetime.py")),
    ("enum", include_str!("lib/enum.py")),
    ("functools", include_str!("lib/functools.py")),
    ("heapq", include_str!("lib/heapq.py")),
    ("itertools", include_str!("lib/itertools.py")),
    ("operator", include_str!("lib/operator.py")),
    ("random", include_str!("lib/random.py")),
    ("statistics", include_str!("lib/statistics.py")),
    ("string", include_str!("lib/string.py")),
    ("textwrap", include_str!("lib/textwrap.py")),
    ("time", include_str!("lib/time.py")),
    ("types", include_str!("lib/types.py")),
    ("typing", include_str!("lib/typing.py")),
];

const FILES: &str = "a plugin has no files of the computer. Keep values in `mod.storage`, and read \
                     the plugin's own files with `mod.read_file(name)`";
const NET: &str = "a plugin has no sockets. Ask a web server with `mod.http_get(url, function)`";
const LATER: &str = "a plugin has no threads. For what comes later use `mod.after(seconds, \
                     function)`, `mod.repeat(seconds, function)` or a `Scheduler`";
const PROGRAMS: &str = "a plugin cannot start programs or load parts of the computer. What the \
                        server can do is in `mod`";
const LOG: &str = "write into the log of the server with `print(...)` or `mod.log(...)`";
const INSIDE: &str = "a plugin cannot look into the interpreter. The log is `print(...)`, and what \
                      the server can do is in `mod`";

/// Modules of Python that plugins do not have, and what to use.
const CLOSED: &[(&str, &str)] = &[
    ("os", FILES),
    ("pathlib", FILES),
    ("shutil", FILES),
    ("glob", FILES),
    ("io", FILES),
    ("tempfile", FILES),
    ("pickle", FILES),
    ("shelve", FILES),
    ("sqlite3", FILES),
    ("csv", FILES),
    ("configparser", FILES),
    ("socket", NET),
    ("ssl", NET),
    ("urllib", NET),
    ("http", NET),
    ("requests", NET),
    ("aiohttp", NET),
    ("websockets", NET),
    ("smtplib", NET),
    ("ftplib", NET),
    ("threading", LATER),
    ("asyncio", LATER),
    ("concurrent", LATER),
    ("queue", LATER),
    ("sched", LATER),
    ("signal", LATER),
    ("subprocess", PROGRAMS),
    ("multiprocessing", PROGRAMS),
    ("ctypes", PROGRAMS),
    ("logging", LOG),
    ("sys", INSIDE),
    ("builtins", INSIDE),
    ("importlib", INSIDE),
    ("inspect", INSIDE),
    ("gc", INSIDE),
    ("traceback", INSIDE),
    ("ast", INSIDE),
    ("dis", INSIDE),
];

/// What the compiler made of the modules in Python, and the places of their variables.
type Compiled = (Arc<Code>, Vec<String>);
static COMPILED: Mutex<BTreeMap<&'static str, Compiled>> = Mutex::new(BTreeMap::new());

fn compiled(name: &'static str, source: &str) -> Res<Compiled> {
    let mut all = COMPILED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(done) = all.get(name) {
        return Ok(done.clone());
    }
    let file: Arc<str> = format!("<{name}>").into();
    let program = crate::parser::parse_source(&file, source)?;
    let mut globals = Globals::default();
    let code = crate::compile::compile(&file, &program, &mut globals, false)?;
    let done = (code, globals.layout().to_vec());
    all.insert(name, done.clone());
    Ok(done)
}

impl PyVm {
    /// Whether a module of Python itself asks.
    fn in_lib(&self) -> bool {
        self.frames.last().is_some_and(|f| f.space != 0)
    }

    pub(crate) fn import(&mut self, name: &str, host: Host) -> Res {
        if name == "_native" && !self.in_lib() {
            return Err(self.no_module(name));
        }
        if let Some(module) = self.modules.get(name) {
            return Ok(module.clone());
        }
        let full = self.scopes.len() + 8 > MAX_NATIVE_DEPTH;
        if full || self.frames.len() + 100 > MAX_CALL_DEPTH {
            return Err(self.too_deep());
        }
        self.consume_fuel(20)?;
        let module = self.unpaid(|vm| {
            let module = vm.make_module(name, host)?;
            if let Some(module) = &module {
                vm.modules.insert(name.to_string(), module.clone());
            }
            Ok(module)
        })?;
        module.ok_or_else(|| self.no_module(name))
    }

    fn make_module(&mut self, name: &str, mut host: Host) -> Res<Option<PyVal>> {
        if let Some((name, source)) = IN_PYTHON.iter().find(|(n, _)| *n == name) {
            let module = self.load_lib(name, source, host.as_deref_mut())?;
            if let Some((above, short)) = name.split_once('.') {
                let above = self.import(above, host)?;
                self.set_attr(&above, short, module.clone(), None)?;
            }
            return Ok(Some(module));
        }
        let mut attrs = BTreeMap::new();
        let natives = match name {
            "re" => {
                crate::regexp::install(self)?;
                return Ok(self.modules.get("re").cloned());
            }
            "math" => {
                use std::f64::consts::{E, PI, TAU};
                let inf = f64::INFINITY;
                for (name, x) in [
                    ("pi", PI),
                    ("e", E),
                    ("tau", TAU),
                    ("inf", inf),
                    ("nan", f64::NAN),
                ] {
                    attrs.insert(name.to_string(), PyVal::Float(x));
                }
                MATH
            }
            "json" => {
                let error = PyVal::Handle(self.make_exception_class(
                    "JSONDecodeError",
                    "ValueError",
                    "json.decoder",
                )?);
                attrs.insert("JSONDecodeError".to_string(), error);
                crate::json_codec::JSON
            }
            "_native" => NATIVE,
            _ => return Ok(None),
        };
        for native in natives {
            let value = self.native_fn(native)?;
            attrs.insert(native.short().to_string(), value);
        }
        let name = name.to_string();
        self.new_obj(HeapObj::Native(NativeObjKind::Module { name, attrs }))
            .map(Some)
    }

    fn load_lib(&mut self, name: &'static str, source: &str, host: Host) -> Res {
        let (code, layout) = compiled(name, source)?;
        let mut globals = Globals::default();
        for name in &layout {
            globals.place(name);
        }
        globals.insert("__name__".to_string(), PyVal::text(name));
        self.libs.push(Lib {
            name,
            globals,
            own: 0,
        });
        let space = self.libs.len() as u32;
        self.fill_builtins(space);
        let module = self.new_obj(HeapObj::Lib(space - 1))?;
        self.run_code(code, space, None, host)?;
        let lib = &mut self.libs[space as usize - 1];
        lib.own = lib.globals.bytes();
        Ok(module)
    }

    fn no_module(&self, name: &str) -> PyError {
        let top = name.split('.').next().unwrap_or(name);
        let mut why = format!("No module named '{name}'");
        if let Some((_, instead)) = CLOSED.iter().find(|(n, _)| *n == top) {
            why = format!("No module named '{top}' in plugins: {instead}");
        } else if top != name
            && self.modules.contains_key(top)
            && !IN_PYTHON.iter().any(|(n, _)| {
                n.strip_prefix(top)
                    .is_some_and(|rest| rest.starts_with('.'))
            })
        {
            why = format!("No module named '{name}'; '{top}' is not a package");
        } else if top != name && !IN_PYTHON.iter().any(|(n, _)| *n == top) {
            why = format!("No module named '{top}'");
        }
        self.runtime_err("ModuleNotFoundError", why)
    }

    pub(crate) fn import_from(&mut self, module: &PyVal, name: &str, mut host: Host) -> Res {
        if let Some(value) = self.try_attr(module, name, host.as_deref_mut())? {
            return Ok(value);
        }
        let of = match self.heap.of(module) {
            Some(HeapObj::Lib(at)) => self.libs[*at as usize].name.to_string(),
            Some(HeapObj::Native(NativeObjKind::Module { name, .. })) => name.clone(),
            _ => "?".to_string(),
        };
        let full = format!("{of}.{name}");
        if IN_PYTHON.iter().any(|(n, _)| *n == full) {
            return self.import(&full, host);
        }
        let mut why = format!("cannot import name '{name}' from '{of}'");
        match self.modules.contains_key("cs16") && of == "cs16" {
            true => {
                let known = self.dir(module)?;
                let known: Vec<&str> = known.iter().map(String::as_str).collect();
                if let Some(near) = crate::object::nearest(name, &known) {
                    why = format!("{why}. Did you mean: '{near}'?");
                }
            }
            false => why.push_str(" (unknown location)"),
        }
        Err(self.runtime_err("ImportError", why))
    }

    /// `from module import *`
    pub(crate) fn import_star(&mut self, module: &PyVal) -> Res<()> {
        let all: Vec<(String, PyVal)> = match self.heap.of(module) {
            Some(HeapObj::Lib(at)) => {
                let globals = &self.libs[*at as usize].globals;
                let listed = globals.get("__all__").and_then(|all| self.all_of(all).ok());
                match listed {
                    Some(names) => {
                        let names = names.iter().filter_map(PyVal::as_str);
                        names
                            .filter_map(|n| Some((n.to_string(), globals.get(n)?.clone())))
                            .collect()
                    }
                    None => globals
                        .iter()
                        .map(|(n, v)| (n.clone(), v.clone()))
                        .collect(),
                }
            }
            Some(HeapObj::Native(NativeObjKind::Module { attrs, .. })) => {
                attrs.iter().map(|(n, v)| (n.clone(), v.clone())).collect()
            }
            _ => return Err(self.runtime_err("ImportError", "this is not a module")),
        };
        self.consume_fuel(all.len() as u64)?;
        let (space, names) = self.frames.last().map_or((0, None), |f| (f.space, f.names));
        for (name, value) in all.into_iter().filter(|(n, _)| !n.starts_with('_')) {
            match names.and_then(|names| self.heap.get_mut(names)) {
                Some(HeapObj::Names(attrs)) => attrs.put(&name, value),
                _ => self.space_mut(space).insert(name, value),
            }
        }
        Ok(())
    }

    // math

    fn one(&self, args: &Args) -> Res<f64> {
        self.float_arg(&args.pos[0])
    }

    fn range_error(&self) -> PyError {
        self.runtime_err("OverflowError", "math range error")
    }

    fn domain_error(&self) -> PyError {
        self.value_err("math domain error")
    }

    /// A result that has become infinite although the argument was not.
    fn finite(&self, x: f64, from: f64) -> Res {
        match x.is_infinite() && from.is_finite() {
            true => Err(self.range_error()),
            false => Ok(PyVal::Float(x)),
        }
    }

    /// `sin` and the like, which have no value for an infinite one.
    fn wave(&self, args: &Args, f: fn(f64) -> f64) -> Res {
        let x = self.one(args)?;
        match x.is_infinite() {
            true => {
                let shown = crate::format::float_repr(x);
                Err(self.value_err(format!("expected a finite input, got {shown}")))
            }
            false => Ok(PyVal::Float(f(x))),
        }
    }

    /// The logarithm of a number, which may be larger than any float.
    fn log_of(&self, value: &PyVal, log: fn(f64) -> f64) -> Res<f64> {
        let number = self.num(value);
        if let Some(Num::Big(n)) = &number
            && !n.is_negative()
        {
            let down = n.bits().saturating_sub(64);
            let top = n.shr(down).to_f64().unwrap_or(1.0);
            return Ok(log(top) + down as f64 * log(2.0));
        }
        let x = match number {
            Some(Num::Big(_)) => -1.0,
            _ => self.float_arg(value)?,
        };
        if x > 0.0 || x.is_nan() {
            return Ok(log(x));
        }
        Err(match self.num(value) {
            Some(Num::Int(_) | Num::Big(_)) => self.value_err("expected a positive input"),
            _ => {
                let shown = crate::format::float_repr(x);
                self.value_err(format!("expected a positive input, got {shown}"))
            }
        })
    }

    /// `floor`, `ceil` and `trunc`; an object can have a method for it.
    fn whole(&mut self, args: &Args, name: &str, f: fn(f64) -> f64, host: Host) -> Res {
        let value = &args.pos[0];
        let method = format!("__{name}__");
        if let Some(value) = self.call_special(value, &method, Vec::new(), host)? {
            return Ok(value);
        }
        match self.num(value) {
            Some(Num::Float(x)) => self.whole_of(f(x)),
            Some(n) => self.new_int(n.big().unwrap_or_default()),
            None if name == "trunc" => {
                let of = self.type_name(value);
                Err(self.type_err(format!("type {of} doesn't define __trunc__ method")))
            }
            None => {
                let x = self.float_arg(value)?;
                self.whole_of(f(x))
            }
        }
    }

    pub(crate) fn big_of(&self, value: &PyVal) -> Res<BigInt> {
        match self.num(value) {
            Some(n) if !matches!(n, Num::Float(_)) => Ok(n.big().unwrap_or_default()),
            _ => match self.index_of(value) {
                Some(n) => Ok(BigInt::from_i64(n)),
                None => {
                    let of = self.type_name(value);
                    let why = format!("'{of}' object cannot be interpreted as an integer");
                    Err(self.type_err(why))
                }
            },
        }
    }

    fn gcd(&mut self, a: BigInt, b: BigInt) -> Res<BigInt> {
        let (mut a, mut b) = (a.abs(), b.abs());
        while !b.is_zero() {
            self.consume_fuel(1 + a.bits() * b.bits() / 65_536)?;
            let rest = a.div_rem(&b).map_or(BigInt::default(), |(_, rest)| rest);
            a = std::mem::replace(&mut b, rest);
        }
        Ok(a)
    }

    /// Multiplies the whole numbers `from..=to`.
    fn row_product(&mut self, from: u64, to: u64) -> Res<BigInt> {
        let mut all = BigInt::from_i64(1);
        for n in from..=to {
            self.consume_fuel(1 + all.bits() / 2048)?;
            all = all.mul(&BigInt::from_i64(n as i64));
            if all.bits() > crate::bigint::MAX_BITS {
                return Err(self.too_big());
            }
        }
        Ok(all)
    }

    /// The arguments of `comb` and `perm`.
    fn choose_args(&self, args: &Args) -> Res<(u64, Option<u64>)> {
        let count = |value: &PyVal, name: &str| -> Res<u64> {
            let n = self.big_of(value)?;
            if n.is_negative() {
                return Err(self.value_err(format!("{name} must be a non-negative integer")));
            }
            Ok(n.to_i64().map_or(u64::MAX >> 2, |n| n as u64))
        };
        let n = count(&args.pos[0], "n")?;
        let k = match args.get(1).filter(|k| !k.is_none()) {
            Some(k) => Some(count(k, "k")?),
            None => None,
        };
        Ok((n, k))
    }

    fn square_root(&mut self, value: &PyVal) -> Res {
        let n = self.big_of(value)?;
        if n.is_negative() {
            return Err(self.value_err("isqrt() argument must be nonnegative"));
        }
        if n.is_zero() {
            return Ok(PyVal::Int(0));
        }
        self.consume_fuel(1 + n.bits() * n.bits() / 65_536)?;
        self.new_int(n.isqrt())
    }

    fn floats(&mut self, value: &PyVal, host: Host) -> Res<Vec<f64>> {
        let items = self.collect_items(value, host)?;
        self.consume_fuel(items.len() as u64 / 8)?;
        items.iter().map(|x| self.float_arg(x)).collect()
    }

    /// Adds without losing digits, by the method of Shewchuk.
    fn exact_sum(&mut self, args: &Args, host: Host) -> Res {
        let all = self.floats(&args.pos[0], host)?;
        let mut parts: Vec<f64> = Vec::new();
        let (mut special, mut infinite) = (0.0, false);
        for x in all {
            if !x.is_finite() {
                infinite |= x.is_infinite();
                special += x;
                continue;
            }
            let mut x = x;
            let mut kept = 0;
            for at in 0..parts.len() {
                let mut y = parts[at];
                if x.abs() < y.abs() {
                    std::mem::swap(&mut x, &mut y);
                }
                let high = x + y;
                let low = y - (high - x);
                if low != 0.0 {
                    parts[kept] = low;
                    kept += 1;
                }
                x = high;
            }
            if x.is_infinite() {
                return Err(self.runtime_err("OverflowError", "intermediate overflow in fsum"));
            }
            parts.truncate(kept);
            parts.push(x);
        }
        if special != 0.0 || special.is_nan() || infinite {
            if special.is_nan() && infinite {
                return Err(self.value_err("-inf + inf in fsum"));
            }
            return Ok(PyVal::Float(special));
        }
        // The largest first; the last step rounds to the even one.
        let mut high = 0.0;
        let mut low = 0.0;
        while let Some(x) = parts.pop() {
            let before: f64 = high;
            high = before + x;
            let rest = high - before;
            low = x - rest;
            if low != 0.0 {
                break;
            }
        }
        if let Some(next) = parts.last()
            && (low < 0.0 && *next < 0.0 || low > 0.0 && *next > 0.0)
        {
            let twice = low * 2.0;
            let more = high + twice;
            if twice == more - high {
                high = more;
            }
        }
        Ok(PyVal::Float(high))
    }
}

/// The length of a vector without an overflow on the way, exact in nearly all last digits.
fn length(all: &[f64]) -> f64 {
    if all.iter().any(|x| x.is_infinite()) {
        return f64::INFINITY;
    }
    if all.iter().any(|x| x.is_nan()) {
        return f64::NAN;
    }
    let most = all.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    if most == 0.0 {
        return 0.0;
    }
    // A power of two: scaling loses nothing.
    let power = ((most.to_bits() >> 52 & 0x7ff) as i32 - 1023).clamp(-1022, 1022);
    let scale = f64::from_bits(((1023 - power) as u64) << 52);
    let (mut sum, mut small1, mut small2) = (1.0f64, 0.0f64, 0.0f64);
    let product = |x: f64, y: f64| {
        let high = x * y;
        (high, x.mul_add(y, -high))
    };
    let add = |sum: &mut f64, small: &mut f64, x: f64| {
        let new = *sum + x;
        *small += x - (new - *sum);
        *sum = new;
    };
    for x in all {
        let x = x * scale;
        let (high, low) = product(x, x);
        add(&mut sum, &mut small1, high);
        small2 += low;
    }
    let mut root = (sum - 1.0 + (small1 + small2)).sqrt();
    let (high, low) = product(-root, root);
    add(&mut sum, &mut small1, high);
    small2 += low;
    let rest = sum - 1.0 + (small1 + small2);
    root += rest / (2.0 * root);
    root / scale
}

macro_rules! simple {
    ($name:literal, |$vm:ident, $x:ident| $body:expr) => {
        func($name, 1, 1, &[], |$vm, a, _| {
            let $x = $vm.one(&a)?;
            $body
        })
    };
}

/// The value of a function that is only there from -1 to 1.
fn unit(vm: &PyVm, x: f64, f: fn(f64) -> f64) -> Res {
    if x.abs() > 1.0 {
        let shown = crate::format::float_repr(x);
        return Err(vm.value_err(format!(
            "expected a number in range from -1 up to 1, got {shown}"
        )));
    }
    Ok(PyVal::Float(f(x)))
}

static MATH: &[Native] = &[
    simple!("math.acos", |vm, x| unit(vm, x, f64::acos)),
    simple!("math.acosh", |vm, x| match x < 1.0 {
        true => {
            let shown = crate::format::float_repr(x);
            let why = format!("expected argument value not less than 1, got {shown}");
            Err(vm.value_err(why))
        }
        false => Ok(PyVal::Float(x.acosh())),
    }),
    simple!("math.asin", |vm, x| unit(vm, x, f64::asin)),
    simple!("math.asinh", |vm, x| Ok(PyVal::Float(x.asinh()))),
    simple!("math.atan", |vm, x| Ok(PyVal::Float(x.atan()))),
    func("math.atan2", 2, 2, &[], |vm, a, _| {
        let (y, x) = (vm.float_arg(&a.pos[0])?, vm.float_arg(&a.pos[1])?);
        Ok(PyVal::Float(y.atan2(x)))
    }),
    simple!("math.atanh", |vm, x| match x.abs() >= 1.0 {
        true => {
            let shown = crate::format::float_repr(x);
            Err(vm.value_err(format!("expected a number between -1 and 1, got {shown}")))
        }
        false => Ok(PyVal::Float(x.atanh())),
    }),
    simple!("math.cbrt", |vm, x| Ok(PyVal::Float(x.cbrt()))),
    func("math.ceil", 1, 1, &[], |vm, a, host| {
        vm.whole(&a, "ceil", f64::ceil, host)
    }),
    func("math.comb", 2, 2, &[], |vm, a, _| {
        let (n, k) = vm.choose_args(&a)?;
        let k = k.unwrap_or(0);
        if k > n {
            return Ok(PyVal::Int(0));
        }
        let k = k.min(n - k);
        let top = vm.row_product(n - k + 1, n)?;
        let down = vm.row_product(1, k)?;
        let all = top.div_rem(&down).map_or(BigInt::default(), |(all, _)| all);
        vm.new_int(all)
    }),
    func("math.copysign", 2, 2, &[], |vm, a, _| {
        let (x, y) = (vm.float_arg(&a.pos[0])?, vm.float_arg(&a.pos[1])?);
        Ok(PyVal::Float(x.copysign(y)))
    }),
    func("math.cos", 1, 1, &[], |vm, a, _| vm.wave(&a, f64::cos)),
    simple!("math.cosh", |vm, x| vm.finite(x.cosh(), x)),
    simple!("math.degrees", |vm, x| Ok(PyVal::Float(
        x * (180.0 / std::f64::consts::PI)
    ))),
    func("math.dist", 2, 2, &[], |vm, a, mut host| {
        let from = vm.floats(&a.pos[0], host.as_deref_mut())?;
        let to = vm.floats(&a.pos[1], host)?;
        if from.len() != to.len() {
            let why = "both points must have the same number of dimensions";
            return Err(vm.value_err(why));
        }
        let apart: Vec<f64> = from.iter().zip(&to).map(|(a, b)| a - b).collect();
        Ok(PyVal::Float(length(&apart)))
    }),
    simple!("math.exp", |vm, x| vm.finite(x.exp(), x)),
    simple!("math.exp2", |vm, x| vm.finite(x.exp2(), x)),
    simple!("math.expm1", |vm, x| vm.finite(x.exp_m1(), x)),
    simple!("math.fabs", |vm, x| Ok(PyVal::Float(x.abs()))),
    func("math.factorial", 1, 1, &[], |vm, a, _| {
        let n = vm.big_of(&a.pos[0])?;
        if n.is_negative() {
            return Err(vm.value_err("factorial() not defined for negative values"));
        }
        let Some(n) = n.to_i64().filter(|n| *n < 100_000) else {
            return Err(vm.too_big());
        };
        let all = vm.row_product(2, n as u64)?;
        vm.new_int(all)
    }),
    func("math.floor", 1, 1, &[], |vm, a, host| {
        vm.whole(&a, "floor", f64::floor, host)
    }),
    func("math.fma", 3, 3, &[], |vm, a, _| {
        let [x, y, z] = [
            vm.float_arg(&a.pos[0])?,
            vm.float_arg(&a.pos[1])?,
            vm.float_arg(&a.pos[2])?,
        ];
        Ok(PyVal::Float(x.mul_add(y, z)))
    }),
    func("math.fmod", 2, 2, &[], |vm, a, _| {
        let (x, y) = (vm.float_arg(&a.pos[0])?, vm.float_arg(&a.pos[1])?);
        if y == 0.0 && !x.is_nan() || x.is_infinite() && !y.is_nan() {
            return Err(vm.domain_error());
        }
        Ok(PyVal::Float(x % y))
    }),
    simple!("math.frexp", |vm, x| {
        if x == 0.0 || !x.is_finite() {
            return vm.new_tuple(vec![PyVal::Float(x), PyVal::Int(0)]);
        }
        let (mut part, mut power) = (x, 0);
        if part.abs() < f64::MIN_POSITIVE {
            part *= 2f64.powi(60);
            power -= 60;
        }
        let bits = part.to_bits();
        power += (bits >> 52 & 0x7ff) as i64 - 1022;
        let part = f64::from_bits(bits & !(0x7ff << 52) | 1022 << 52);
        vm.new_tuple(vec![PyVal::Float(part), PyVal::Int(power)])
    }),
    func("math.fsum", 1, 1, &[], |vm, a, host| vm.exact_sum(&a, host)),
    func("math.gcd", 0, ANY, &[], |vm, a, _| {
        let mut all = BigInt::default();
        for value in &a.pos {
            let n = vm.big_of(value)?;
            all = vm.gcd(all, n)?;
        }
        vm.new_int(all)
    }),
    func("math.hypot", 0, ANY, &[], |vm, a, _| {
        let all: Res<Vec<f64>> = a.pos.iter().map(|x| vm.float_arg(x)).collect();
        Ok(PyVal::Float(length(&all?)))
    }),
    func(
        "math.isclose",
        2,
        2,
        &["a", "b", "rel_tol", "abs_tol"],
        |vm, a, _| {
            let (x, y) = (vm.float_arg(&a.pos[0])?, vm.float_arg(&a.pos[1])?);
            let relative = a.get(2).map_or(Ok(1e-9), |t| vm.float_arg(t))?;
            let most = a.get(3).map_or(Ok(0.0), |t| vm.float_arg(t))?;
            if relative < 0.0 || most < 0.0 {
                return Err(vm.value_err("tolerances must be non-negative"));
            }
            if x == y || x.is_infinite() || y.is_infinite() {
                return Ok(PyVal::Bool(x == y));
            }
            let apart = (x - y).abs();
            let near =
                apart <= (relative * y).abs() || apart <= (relative * x).abs() || apart <= most;
            Ok(PyVal::Bool(near))
        },
    ),
    simple!("math.isfinite", |vm, x| Ok(PyVal::Bool(x.is_finite()))),
    simple!("math.isinf", |vm, x| Ok(PyVal::Bool(x.is_infinite()))),
    simple!("math.isnan", |vm, x| Ok(PyVal::Bool(x.is_nan()))),
    func("math.isqrt", 1, 1, &[], |vm, a, _| {
        vm.square_root(&a.pos[0])
    }),
    func("math.lcm", 0, ANY, &[], |vm, a, _| {
        let mut all = BigInt::from_i64(1);
        for value in &a.pos {
            let n = vm.big_of(value)?;
            if n.is_zero() {
                return Ok(PyVal::Int(0));
            }
            let common = vm.gcd(all.clone(), n.clone())?;
            let part = all
                .div_rem(&common)
                .map_or(BigInt::default(), |(part, _)| part);
            all = part.mul(&n).abs();
            if all.bits() > crate::bigint::MAX_BITS {
                return Err(vm.too_big());
            }
        }
        vm.new_int(all)
    }),
    func("math.ldexp", 2, 2, &[], |vm, a, _| {
        let x = vm.float_arg(&a.pos[0])?;
        let mut power = vm.whole_arg(&a.pos[1])?.clamp(-5000, 5000);
        let mut value = x;
        while power > 1000 {
            value *= 2f64.powi(1000);
            power -= 1000;
        }
        while power < -1000 {
            value *= 2f64.powi(-1000);
            power += 1000;
        }
        vm.finite(value * 2f64.powi(power as i32), x)
    }),
    func("math.log", 1, 2, &[], |vm, a, _| {
        let top = vm.log_of(&a.pos[0], f64::ln)?;
        let Some(base) = a.get(1) else {
            return Ok(PyVal::Float(top));
        };
        let base = vm.log_of(base, f64::ln)?;
        if base == 0.0 {
            return Err(vm.runtime_err("ZeroDivisionError", "division by zero"));
        }
        Ok(PyVal::Float(top / base))
    }),
    func("math.log10", 1, 1, &[], |vm, a, _| {
        vm.log_of(&a.pos[0], f64::log10).map(PyVal::Float)
    }),
    simple!("math.log1p", |vm, x| match x <= -1.0 {
        true => {
            let shown = crate::format::float_repr(x);
            Err(vm.value_err(format!("expected argument value > -1, got {shown}")))
        }
        false => Ok(PyVal::Float(x.ln_1p())),
    }),
    func("math.log2", 1, 1, &[], |vm, a, _| {
        vm.log_of(&a.pos[0], f64::log2).map(PyVal::Float)
    }),
    simple!("math.modf", |vm, x| {
        let whole = x.trunc();
        let part = if x.is_infinite() {
            0f64.copysign(x)
        } else {
            (x - whole).copysign(x)
        };
        vm.new_tuple(vec![PyVal::Float(part), PyVal::Float(whole)])
    }),
    func("math.nextafter", 2, 2, &[], |vm, a, _| {
        let (x, to) = (vm.float_arg(&a.pos[0])?, vm.float_arg(&a.pos[1])?);
        Ok(PyVal::Float(if x.is_nan() || to.is_nan() {
            f64::NAN
        } else if x == to {
            to
        } else if to > x {
            x.next_up()
        } else {
            x.next_down()
        }))
    }),
    func("math.perm", 1, 2, &[], |vm, a, _| {
        let (n, k) = vm.choose_args(&a)?;
        let k = k.unwrap_or(n);
        if k > n {
            return Ok(PyVal::Int(0));
        }
        let all = vm.row_product(n - k + 1, n)?;
        vm.new_int(all)
    }),
    func("math.pow", 2, 2, &[], |vm, a, _| {
        let (x, y) = (vm.float_arg(&a.pos[0])?, vm.float_arg(&a.pos[1])?);
        let result = x.powf(y);
        if x.is_finite() && y.is_finite() {
            if result.is_nan() || x == 0.0 && y < 0.0 {
                return Err(vm.domain_error());
            }
            if result.is_infinite() {
                return Err(vm.range_error());
            }
        }
        Ok(PyVal::Float(result))
    }),
    func("math.prod", 1, 1, &["", "start"], |vm, a, mut host| {
        let mut all = a.get(1).cloned().unwrap_or(PyVal::Int(1));
        let it = vm.iter(a.at(0), host.as_deref_mut())?;
        while let Some(value) = vm.next(&it, host.as_deref_mut())? {
            vm.consume_fuel(1)?;
            all = vm.binary(crate::ast::BinOp::Mul, all, value, host.as_deref_mut())?;
        }
        Ok(all)
    }),
    simple!("math.radians", |vm, x| Ok(PyVal::Float(
        x * (std::f64::consts::PI / 180.0)
    ))),
    func("math.remainder", 2, 2, &[], |vm, a, _| {
        let (x, y) = (vm.float_arg(&a.pos[0])?, vm.float_arg(&a.pos[1])?);
        if x.is_nan() || y.is_nan() {
            return Ok(PyVal::Float(f64::NAN));
        }
        if x.is_infinite() || y == 0.0 {
            return Err(vm.domain_error());
        }
        if y.is_infinite() {
            return Ok(PyVal::Float(x));
        }
        let (far, step) = (x.abs(), y.abs());
        let rest = far % step;
        let other = step - rest;
        let rest = if rest < other {
            rest
        } else if rest > other {
            -other
        } else {
            rest - 2.0 * ((0.5 * (far - rest)) % step)
        };
        Ok(PyVal::Float(1f64.copysign(x) * rest))
    }),
    func("math.sin", 1, 1, &[], |vm, a, _| vm.wave(&a, f64::sin)),
    simple!("math.sinh", |vm, x| vm.finite(x.sinh(), x)),
    simple!("math.sqrt", |vm, x| match x < 0.0 {
        true => {
            let shown = crate::format::float_repr(x);
            Err(vm.value_err(format!("expected a nonnegative input, got {shown}")))
        }
        false => Ok(PyVal::Float(x.sqrt())),
    }),
    func("math.sumprod", 2, 2, &[], |vm, a, mut host| {
        let x = vm.collect_items(&a.pos[0], host.as_deref_mut())?;
        let y = vm.collect_items(&a.pos[1], host.as_deref_mut())?;
        if x.len() != y.len() {
            return Err(vm.value_err("Inputs are not the same length"));
        }
        let mut all = PyVal::Int(0);
        for (x, y) in x.into_iter().zip(y) {
            vm.consume_fuel(1)?;
            let part = vm.binary(crate::ast::BinOp::Mul, x, y, host.as_deref_mut())?;
            all = vm.binary(crate::ast::BinOp::Add, all, part, host.as_deref_mut())?;
        }
        Ok(all)
    }),
    func("math.tan", 1, 1, &[], |vm, a, _| vm.wave(&a, f64::tan)),
    simple!("math.tanh", |vm, x| Ok(PyVal::Float(x.tanh()))),
    func("math.trunc", 1, 1, &[], |vm, a, host| {
        vm.whole(&a, "trunc", f64::trunc, host)
    }),
    simple!("math.ulp", |vm, x| {
        let x = x.abs();
        Ok(PyVal::Float(match x.is_finite() {
            true if x == f64::MAX => x - x.next_down(),
            true => x.next_up() - x,
            false => x,
        }))
    }),
];

/// The generator of random numbers of CPython (MT19937): with the same seed the same numbers.
#[derive(Debug, Clone)]
pub struct Twister {
    state: Vec<u32>,
    at: usize,
}

impl Twister {
    const N: usize = 624;

    fn simple(seed: u32) -> Self {
        let mut state = vec![seed];
        for at in 1..Self::N {
            let last = state[at - 1];
            state.push(
                1_812_433_253u32
                    .wrapping_mul(last ^ last >> 30)
                    .wrapping_add(at as u32),
            );
        }
        Self { state, at: Self::N }
    }

    fn new(key: &[u32]) -> Self {
        let mut all = Self::simple(19_650_218);
        let state = &mut all.state;
        let (mut i, mut j) = (1, 0);
        for _ in 0..Self::N.max(key.len()) {
            let last = state[i - 1];
            state[i] = (state[i] ^ (last ^ last >> 30).wrapping_mul(1_664_525))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= Self::N {
                state[0] = state[Self::N - 1];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
        }
        for _ in 0..Self::N - 1 {
            let last = state[i - 1];
            state[i] =
                (state[i] ^ (last ^ last >> 30).wrapping_mul(1_566_083_941)).wrapping_sub(i as u32);
            i += 1;
            if i >= Self::N {
                state[0] = state[Self::N - 1];
                i = 1;
            }
        }
        state[0] = 0x8000_0000;
        all
    }

    fn next(&mut self) -> u32 {
        if self.at >= Self::N {
            for at in 0..Self::N {
                let y = self.state[at] & 0x8000_0000 | self.state[(at + 1) % Self::N] & 0x7fff_ffff;
                let odd = if y & 1 == 1 { 0x9908_b0df } else { 0 };
                self.state[at] = self.state[(at + 397) % Self::N] ^ y >> 1 ^ odd;
            }
            self.at = 0;
        }
        let mut y = self.state[self.at];
        self.at += 1;
        y ^= y >> 11;
        y ^= y << 7 & 0x9d2c_5680;
        y ^= y << 15 & 0xefc6_0000;
        y ^ y >> 18
    }
}

/// SHA-512, of which `random.seed` takes the seed of a text.
fn sha512(data: &[u8]) -> [u8; 64] {
    // The first 64 bits behind the point of the cube roots of the first 80 primes, and of the
    // square roots of the first 8.
    fn primes() -> impl Iterator<Item = u128> {
        (2u128..).filter(|n| (2..*n).take_while(|d| d * d <= *n).all(|d| n % d != 0))
    }
    // The largest `x` with `x^power <= prime * 2^(64 * power)`, without its whole part.
    fn root(prime: u128, power: u32) -> u64 {
        let target = BigInt::from_i64(prime as i64).shl(64 * u64::from(power));
        let (mut low, mut high) = (0u128, 1u128 << 70);
        while high - low > 1 {
            let mid = (low + high) / 2;
            let one = BigInt::from_i64((mid >> 40) as i64).shl(40);
            let one = one.add(&BigInt::from_i64((mid & ((1 << 40) - 1)) as i64));
            let mut all = one.clone();
            for _ in 1..power {
                all = all.mul(&one);
            }
            if all > target { high = mid } else { low = mid }
        }
        low as u64
    }
    static TABLES: std::sync::OnceLock<(Vec<u64>, Vec<u64>)> = std::sync::OnceLock::new();
    let (k, start) = TABLES.get_or_init(|| {
        let k = primes().take(80).map(|p| root(p, 3)).collect();
        (k, primes().take(8).map(|p| root(p, 2)).collect())
    });
    let mut h: Vec<u64> = start.clone();
    let mut all = data.to_vec();
    all.push(0x80);
    while all.len() % 128 != 112 {
        all.push(0);
    }
    all.extend((data.len() as u128 * 8).to_be_bytes());
    for block in all.chunks(128) {
        let mut w: Vec<u64> = block
            .chunks(8)
            .map(|b| b.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
            .collect();
        for at in 16..80 {
            let (a, b) = (w[at - 15], w[at - 2]);
            let a = a.rotate_right(1) ^ a.rotate_right(8) ^ a >> 7;
            let b = b.rotate_right(19) ^ b.rotate_right(61) ^ b >> 6;
            w.push(
                w[at - 16]
                    .wrapping_add(a)
                    .wrapping_add(w[at - 7])
                    .wrapping_add(b),
            );
        }
        let mut v = h.clone();
        for at in 0..80 {
            let e = v[4];
            let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
            let pick = e & v[5] ^ !e & v[6];
            let one = [v[7], s1, pick, k[at], w[at]]
                .iter()
                .fold(0u64, |n, x| n.wrapping_add(*x));
            let a = v[0];
            let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
            let two = s0.wrapping_add(a & v[1] ^ a & v[2] ^ v[1] & v[2]);
            v.rotate_right(1);
            v[4] = v[4].wrapping_add(one);
            v[0] = one.wrapping_add(two);
        }
        h.iter_mut()
            .zip(v)
            .for_each(|(h, v)| *h = h.wrapping_add(v));
    }
    let mut out = [0; 64];
    for (place, h) in out.chunks_mut(8).zip(&h) {
        place.copy_from_slice(&h.to_be_bytes());
    }
    out
}

impl PyVm {
    fn random_u32(&mut self) -> u32 {
        match &mut self.twister {
            Some(twister) => twister.next(),
            None => (self.next_rand_u64() >> 32) as u32,
        }
    }

    fn random_float(&mut self) -> f64 {
        let (a, b) = (self.random_u32() >> 5, self.random_u32() >> 6);
        (f64::from(a) * 67_108_864.0 + f64::from(b)) / 9_007_199_254_740_992.0
    }

    fn random_bits(&mut self, count: u64) -> Res<BigInt> {
        if count > crate::bigint::MAX_BITS {
            return Err(self.too_big());
        }
        self.consume_fuel(count / 256)?;
        let mut all = Vec::with_capacity(count as usize / 32 + 1);
        let mut done = 0;
        while done < count {
            let left = count - done;
            all.push(self.random_u32() >> 32u64.saturating_sub(left));
            done += 32;
        }
        Ok(BigInt::from_parts(all))
    }

    /// A number below `n`, which is above 0, as CPython finds it.
    fn random_below(&mut self, n: u64) -> u64 {
        let bits = 64 - n.leading_zeros();
        loop {
            let mut value = u64::from(self.random_u32() >> 32u32.saturating_sub(bits));
            if bits > 32 {
                value |= u64::from(self.random_u32() >> (64 - bits)) << 32;
            }
            if value < n {
                return value;
            }
        }
    }

    /// `start` and a number below `(stop - start) / step` steps more, for numbers of any size.
    fn random_big(&mut self, start: &BigInt, stop: &BigInt, step: &BigInt) -> Res<Option<PyVal>> {
        let one = BigInt::from_i64(if step.is_negative() { 1 } else { -1 });
        let last = stop.sub(start).add(step).add(&one);
        let count = last.div_rem(step).map_or(BigInt::default(), |(n, _)| n);
        if count.is_negative() || count.is_zero() {
            return Ok(None);
        }
        loop {
            self.consume_fuel(1)?;
            let at = self.random_bits(count.bits())?;
            if at.sub(&count).is_negative() {
                return self.new_int(start.add(&at.mul(step))).map(Some);
            }
        }
    }

    fn seed(&mut self, value: &PyVal) -> Res<()> {
        let n = match (self.plain(value.clone()), self.heap.of(value)) {
            (PyVal::None, _) => {
                self.twister = None;
                return Ok(());
            }
            (PyVal::Str(text), _) => {
                self.consume_fuel(text.len() as u64 / 16)?;
                let mut bytes = text.into_bytes();
                let hash = sha512(&bytes);
                bytes.extend(hash);
                bytes_number(&bytes)
            }
            (_, Some(HeapObj::Bytes(bytes))) => {
                let mut bytes = bytes.to_vec();
                self.consume_fuel(bytes.len() as u64 / 16)?;
                let hash = sha512(&bytes);
                bytes.extend(hash);
                bytes_number(&bytes)
            }
            (value, _) => match self.num(&value) {
                Some(Num::Float(_)) => {
                    // The bits of its hash, as CPython does it.
                    let hash = self.hash(&value, None)?;
                    BigInt::from_i64(hash)
                }
                Some(n) => n.big().unwrap_or_default().abs(),
                None => {
                    let why = "The only supported seed types are:\nNone, int, float, str, bytes, \
                               and bytearray.";
                    return Err(self.type_err(why));
                }
            },
        };
        self.consume_fuel(20)?;
        let n = match n.is_negative() {
            true => n.add(&BigInt::from_i64(1).shl(64)),
            false => n,
        };
        let hex = n.digits(16);
        let mut key = Vec::new();
        for part in hex.as_bytes().rchunks(8) {
            let part = std::str::from_utf8(part).unwrap_or("0");
            key.push(u32::from_str_radix(part, 16).unwrap_or(0));
        }
        self.twister = Some(Twister::new(&key));
        Ok(())
    }

    /// `randrange(start, stop, step)`
    fn random_range(&mut self, args: &Args) -> Res {
        let mut n = Vec::new();
        let given: Vec<&PyVal> = args.pos.iter().filter(|v| !v.is_unbound()).collect();
        for value in &given {
            n.push(self.whole_arg(value)?);
        }
        if given
            .iter()
            .any(|v| matches!(self.num(v), Some(Num::Big(_))))
        {
            let mut n = given.iter().map(|v| self.big_of(v));
            let mut n = || n.next().transpose();
            let (first, second, third) = (n()?.unwrap_or_default(), n()?, n()?);
            let (start, stop) = match second {
                Some(stop) => (first, stop),
                None => (BigInt::default(), first),
            };
            let step = third.unwrap_or_else(|| BigInt::from_i64(1));
            if step.is_zero() {
                return Err(self.value_err("zero step for randrange()"));
            }
            let found = self.random_big(&start, &stop, &step)?;
            return found.ok_or_else(|| self.value_err("empty range for randrange()"));
        }
        let (start, stop, step) = match n[..] {
            [stop] => (0, stop, 1),
            [start, stop] => (start, stop, 1),
            [start, stop, step] => (start, stop, step),
            _ => return Ok(PyVal::None),
        };
        if step == 0 {
            return Err(self.value_err("zero step for randrange()"));
        }
        let count = crate::ops::range_len(start, stop, step);
        if count == 0 {
            return Err(self.value_err(match n[..] {
                [_] => "empty range for randrange()".to_string(),
                [_, _] => format!("empty range in randrange({start}, {stop})"),
                _ => format!("empty range in randrange({start}, {stop}, {step})"),
            }));
        }
        let at = self.random_below(count);
        let value = i128::from(start) + i128::from(at) * i128::from(step);
        Ok(PyVal::Int(value as i64))
    }

    /// The items of something that can be asked by numbers.
    fn row(&mut self, value: &PyVal, why: &str, host: Host) -> Res<Vec<PyVal>> {
        match self.heap.of(value) {
            Some(HeapObj::Set(_) | HeapObj::FrozenSet(_) | HeapObj::Dict(_)) => {
                Err(self.type_err(why))
            }
            _ => {
                let items = self.collect_items(value, host)?;
                self.consume_fuel(items.len() as u64 / 64)?;
                Ok(items)
            }
        }
    }

    fn choice(&mut self, value: &PyVal, mut host: Host) -> Res {
        let len = self.len_of(value, host.as_deref_mut())?;
        if len == 0 {
            return Err(self.runtime_err("IndexError", "Cannot choose from an empty sequence"));
        }
        let at = self.random_below(len as u64);
        self.get_item(value, &PyVal::Int(at as i64), host)
    }

    fn shuffle(&mut self, args: &Args) -> Res {
        let len = match self.heap.of(&args.pos[0]) {
            Some(HeapObj::List(items)) => items.len(),
            Some(HeapObj::Deque { items, .. }) => items.len(),
            _ => {
                let of = self.type_name(&args.pos[0]);
                let why = format!("'{of}' object does not support item assignment");
                return Err(self.type_err(why));
            }
        };
        self.consume_fuel(len as u64 / 8)?;
        let mut swaps = Vec::with_capacity(len);
        for at in (1..len).rev() {
            swaps.push((at, self.random_below(at as u64 + 1) as usize));
        }
        if let PyVal::Handle(id) = &args.pos[0] {
            match self.heap.get_mut(*id) {
                Some(HeapObj::List(items)) => swaps.iter().for_each(|(a, b)| items.swap(*a, *b)),
                Some(HeapObj::Deque { items, .. }) => {
                    swaps.iter().for_each(|(a, b)| items.swap(*a, *b));
                }
                _ => {}
            }
        }
        Ok(PyVal::None)
    }

    fn sample(&mut self, value: &PyVal, count: &PyVal, host: Host) -> Res {
        let why = "Population must be a sequence.  For dicts or sets, use sorted(d).";
        let mut pool = self.row(value, why, host)?;
        let n = pool.len();
        let count = usize::try_from(self.whole_arg(count)?)
            .ok()
            .filter(|k| *k <= n);
        let Some(count) = count else {
            return Err(self.value_err("Sample larger than population or is negative"));
        };
        self.consume_fuel(count as u64 / 8)?;
        let mut size = 21.0;
        if count > 5 {
            size += 4f64.powf((count as f64 * 3.0).log(4.0).ceil());
        }
        let mut out = Vec::with_capacity(count);
        if n as f64 <= size {
            for at in 0..count {
                let j = self.random_below((n - at) as u64) as usize;
                out.push(pool[j].clone());
                pool[j] = pool[n - at - 1].clone();
            }
        } else {
            let mut taken = std::collections::HashSet::new();
            while out.len() < count {
                let j = self.random_below(n as u64) as usize;
                if taken.insert(j) {
                    out.push(pool[j].clone());
                }
            }
        }
        self.new_list(out)
    }

    fn strftime(&mut self, args: &Args) -> Res {
        let format = self.val_to_str(&args.pos[0]);
        let mut parts = Vec::new();
        for value in self.to_vec(&args.pos[1])? {
            parts.push(self.whole_arg(&value)?);
        }
        let [
            year,
            month,
            day,
            hour,
            minute,
            second,
            weekday,
            yearday,
            micro,
        ] = parts[..]
        else {
            return Err(self.type_err("a time has nine parts"));
        };
        let (zone, zone_name) = (self.val_to_str(&args.at(2)), self.val_to_str(&args.at(3)));
        const DAYS: [&str; 7] = [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
        ];
        const MONTHS: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let day_name = DAYS[weekday.rem_euclid(7) as usize];
        let month_name = MONTHS[(month - 1).rem_euclid(12) as usize];
        let hour12 = (hour + 11) % 12 + 1;
        let sunday = (weekday + 1) % 7;
        // The year and week of ISO 8601.
        let iso = || {
            let long = |y: i64| {
                let first =
                    |y: i64| (y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400)) % 7;
                if first(y) == 4 || first(y - 1) == 3 {
                    53
                } else {
                    52
                }
            };
            let week = (yearday - 1 - weekday + 10) / 7;
            match week {
                0 => (year - 1, long(year - 1)),
                53.. if week > long(year) => (year + 1, 1),
                _ => (year, week),
            }
        };
        let mut out = String::new();
        let mut rest = format.chars();
        while let Some(c) = rest.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            let mut what = rest.next();
            // Without the zeros in front: `-` on Linux, `#` on Windows.
            let bare = matches!(what, Some('-' | '#'));
            if bare {
                what = rest.next();
            }
            let number = |n: i64, width: usize| match bare {
                true => n.to_string(),
                false => format!("{n:0width$}"),
            };
            out += &match what {
                Some('a') => day_name[..3].to_string(),
                Some('A') => day_name.to_string(),
                Some('b' | 'h') => month_name[..3].to_string(),
                Some('B') => month_name.to_string(),
                Some('c') => format!(
                    "{} {} {day:2} {hour:02}:{minute:02}:{second:02} {year:04}",
                    &day_name[..3],
                    &month_name[..3]
                ),
                Some('C') => number(year / 100, 2),
                Some('d') => number(day, 2),
                Some('D' | 'x') => format!("{month:02}/{day:02}/{:02}", year % 100),
                Some('e') => format!("{day:2}"),
                Some('f') => format!("{micro:06}"),
                Some('F') => format!("{year:04}-{month:02}-{day:02}"),
                Some('g') => number(iso().0 % 100, 2),
                Some('G') => format!("{:04}", iso().0),
                Some('H') => number(hour, 2),
                Some('I') => number(hour12, 2),
                Some('j') => number(yearday, 3),
                Some('m') => number(month, 2),
                Some('M') => number(minute, 2),
                Some('n') => "\n".to_string(),
                Some('p') => if hour < 12 { "AM" } else { "PM" }.to_string(),
                Some('r') => {
                    let half = if hour < 12 { "AM" } else { "PM" };
                    format!("{hour12:02}:{minute:02}:{second:02} {half}")
                }
                Some('R') => format!("{hour:02}:{minute:02}"),
                Some('S') => number(second, 2),
                Some('t') => "\t".to_string(),
                Some('T' | 'X') => format!("{hour:02}:{minute:02}:{second:02}"),
                Some('u') => (weekday + 1).to_string(),
                Some('U') => number((yearday + 6 - sunday) / 7, 2),
                Some('V') => number(iso().1, 2),
                Some('w') => sunday.to_string(),
                Some('W') => number((yearday + 6 - weekday) / 7, 2),
                Some('y') => number(year.rem_euclid(100), 2),
                Some('Y') => number(year, 4),
                Some('z') => zone.clone(),
                Some('Z') => zone_name.clone(),
                Some('%') => "%".to_string(),
                _ => return Err(self.value_err("Invalid format string")),
            };
            if out.len() > crate::vm::MAX_STR_LEN {
                return Err(self.too_long(out.len()));
            }
        }
        self.new_text(out)
    }
}

fn bytes_number(bytes: &[u8]) -> BigInt {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    BigInt::parse(&hex, 16).unwrap_or_default()
}

/// What the modules in Python need of the interpreter; plugins cannot import it.
static NATIVE: &[Native] = &[
    func("random.random", 0, 0, &[], |vm, _, _| {
        Ok(PyVal::Float(vm.random_float()))
    }),
    func("random.seed", 0, 2, &["a", "version"], |vm, a, _| {
        vm.seed(&a.at(0))?;
        Ok(PyVal::None)
    }),
    func("random.getrandbits", 1, 1, &[], |vm, a, _| {
        let Ok(count) = u64::try_from(vm.whole_arg(&a.pos[0])?) else {
            return Err(vm.value_err("Cannot convert negative int"));
        };
        let bits = vm.random_bits(count)?;
        vm.new_int(bits)
    }),
    func("random.randint", 2, 2, &["a", "b"], |vm, a, _| {
        let (low, high) = (vm.whole_arg(&a.pos[0])?, vm.whole_arg(&a.pos[1])?);
        if a.pos.iter().any(|v| matches!(vm.num(v), Some(Num::Big(_)))) {
            let one = BigInt::from_i64(1);
            let (low, high) = (vm.big_of(&a.pos[0])?, vm.big_of(&a.pos[1])?.add(&one));
            let found = vm.random_big(&low, &high, &one)?;
            return found.ok_or_else(|| vm.value_err("empty range in randint()"));
        }
        if low > high {
            return Err(vm.value_err(format!("empty range in randint({low}, {high})")));
        }
        let count = (i128::from(high) - i128::from(low) + 1) as u64;
        let at = match count {
            0 => vm.next_rand_u64(),
            count => vm.random_below(count),
        };
        Ok(PyVal::Int((i128::from(low) + i128::from(at)) as i64))
    }),
    func(
        "random.randrange",
        1,
        3,
        &["start", "stop", "step"],
        |vm, a, _| vm.random_range(&a),
    ),
    func("random.uniform", 2, 2, &["a", "b"], |vm, a, _| {
        let (from, to) = (&a.pos[0], &a.pos[1]);
        let (Some(x), Some(y)) = (vm.num(from), vm.num(to)) else {
            let (from, to) = (vm.type_name(from), vm.type_name(to));
            let why = format!("unsupported operand type(s) for -: '{to}' and '{from}'");
            return Err(vm.type_err(why));
        };
        let (x, y) = (vm.float_of(&x)?, vm.float_of(&y)?);
        Ok(PyVal::Float(x + (y - x) * vm.random_float()))
    }),
    func("random.choice", 1, 1, &["seq"], |vm, a, host| {
        vm.choice(&a.pos[0], host)
    }),
    func("random.shuffle", 1, 1, &["x"], |vm, a, _| vm.shuffle(&a)),
    func("random.sample_of", 2, 2, &[], |vm, a, host| {
        vm.sample(&a.pos[0], &a.pos[1], host)
    }),
    func("time.time", 0, 0, &[], |_, _, _| {
        Ok(PyVal::Float(crate::clock::unix_seconds()))
    }),
    func("time.monotonic", 0, 0, &[], |vm, _, _| {
        // From an hour before the plugin was loaded: a plugin may take 0 for "never".
        Ok(PyVal::Float(vm.born.elapsed().as_secs_f64() + 3600.0))
    }),
    func("time.local", 1, 1, &[], |vm, a, _| {
        let at = vm.whole_arg(&a.pos[0])?;
        Ok(match cs_amxx::clock::local_time(at) {
            Some(parts) => PyVal::tuple(parts.map(PyVal::Int)),
            None => PyVal::None,
        })
    }),
    func("time.zone_name", 0, 0, &[], |vm, _, _| {
        let name = cs_amxx::clock::format_time("%Z", crate::clock::unix_seconds() as i64);
        vm.new_text(name.unwrap_or_default())
    }),
    func("time.strftime", 2, 4, &[], |vm, a, _| vm.strftime(&a)),
    func("_native.deque", 0, 0, &[], |vm, _, _| {
        Ok(PyVal::Handle(vm.kind_id(crate::value::Kind::Deque)))
    }),
    // The field of a named tuple: a property that needs no function.
    func("_native.field", 1, 1, &[], |vm, a, _| {
        let parts = [a.at(0), PyVal::None, PyVal::None, PyVal::None];
        vm.new_obj(HeapObj::Property(Box::new(parts)))
    }),
    // `true` if objects of a class have all of these methods.
    func("_native.has", 2, 2, &[], |vm, a, _| {
        let PyVal::Handle(id) = a.pos[0] else {
            return Ok(PyVal::Bool(false));
        };
        for name in vm.to_vec(&a.pos[1])? {
            let name = vm.val_to_str(&name);
            if name == "__hash__" && !vm.can_hash(id) {
                return Ok(PyVal::Bool(false));
            }
            if vm.type_attr(id, &name).is_none_or(|found| found.is_none()) {
                return Ok(PyVal::Bool(false));
            }
        }
        Ok(PyVal::Bool(true))
    }),
    func("_native.kind", 1, 1, &[], |vm, a, _| {
        let name = vm.val_to_str(&a.pos[0]);
        let kinds = &crate::value::Kind::ALL;
        let kind = kinds
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(kind, _)| *kind);
        Ok(kind.map_or(PyVal::None, |kind| PyVal::Handle(vm.kind_id(kind))))
    }),
    func("_native.alias", 3, 4, &[], |vm, a, _| {
        let alias = crate::value::PyAlias {
            text: vm.val_to_str(&a.pos[0]),
            origin: a.at(1),
            args: vm.to_vec(&a.pos[2])?,
            union: a.get(3).is_some_and(|v| vm.is_truthy(v)),
        };
        vm.new_obj(HeapObj::Alias(Box::new(alias)))
    }),
    func("_native.type_text", 1, 1, &[], |vm, a, _| {
        let text = vm.type_text(&a.pos[0]);
        vm.new_text(text)
    }),
    // Makes a function of a text that a module of Python wrote, as `dataclass` does it.
    func("_native.define", 3, 3, &[], |vm, a, host| {
        let (source, name) = (vm.val_to_str(&a.pos[0]), vm.val_to_str(&a.pos[1]));
        vm.define(&source, &name, &a.pos[2], host)
    }),
    func("_native.frozen_set", 3, 3, &[], |vm, a, _| {
        let name = vm.val_to_str(&a.pos[1]);
        if let PyVal::Handle(id) = &a.pos[0] {
            vm.set_own_attr(*id, &name, a.at(2), None)?;
        }
        Ok(PyVal::None)
    }),
    func("_native.is_function", 1, 1, &[], |vm, a, _| {
        Ok(PyVal::Bool(matches!(
            vm.heap.of(&a.pos[0]),
            Some(HeapObj::Function(_))
        )))
    }),
    func("_native.signature", 1, 1, &[], |vm, a, _| {
        // How many arguments a function has at most, for `singledispatch` and the like.
        let Some(HeapObj::Function(f)) = vm.heap.of(&a.pos[0]) else {
            return Ok(PyVal::None);
        };
        let names = f
            .params
            .positional
            .iter()
            .map(|n| PyVal::text(&**n))
            .collect::<Vec<_>>();
        Ok(PyVal::tuple(names))
    }),
    func("_native.nothing", 0, ANY, NAMES, |_, _, _| Ok(PyVal::None)),
];

impl PyVm {
    fn define(&mut self, source: &str, name: &str, values: &PyVal, host: Host) -> Res {
        self.consume_fuel(source.len() as u64 / 16)?;
        let file: Arc<str> = Arc::from("<made>");
        let program = crate::parser::parse_source(&file, source)?;
        // Its variables are those of the module that asks, and the names given with it.
        let space = self.frames.last().map_or(0, |f| f.space);
        if space == 0 {
            return Err(self.type_err("only for the modules of Python"));
        }
        let mut globals = std::mem::take(&mut self.libs[space as usize - 1].globals);
        let made = crate::compile::compile(&file, &program, &mut globals, false);
        self.libs[space as usize - 1].globals = globals;
        let code = made?;
        self.fill_builtins(space);
        let values: HashMap<Name, PyVal> = match self.heap.of(values) {
            Some(HeapObj::Dict(entries)) => entries
                .iter()
                .filter_map(|(k, v)| Some((Name::from(k.to_val().as_str()?), v.clone())))
                .collect(),
            _ => HashMap::new(),
        };
        self.run_code(code, space, None, host)?;
        let maker = self.space(space).get(name).cloned().unwrap_or(PyVal::None);
        let args = Args {
            pos: Vec::new(),
            named: values.into_iter().collect(),
        };
        self.call(&maker, args, None)
    }
}
