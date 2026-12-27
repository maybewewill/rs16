//! Exceptions: their classes, how they are raised and caught, and their texts.

use crate::builtins::Args;
use crate::error::{CallFrame, PyError};
use crate::object::write_text;
use crate::value::{Attrs, ExcData, HeapObj, Inner, Kind, Name, ObjId, PyClass, PyInstance, PyVal};
use crate::vm::{Host, PyVm, Res};

/// The exceptions of Python and what each is derived from.
const CLASSES: [(&str, &str); 62] = [
    ("Exception", "BaseException"),
    ("SystemExit", "BaseException"),
    ("KeyboardInterrupt", "BaseException"),
    ("GeneratorExit", "BaseException"),
    ("StopIteration", "Exception"),
    ("StopAsyncIteration", "Exception"),
    ("ArithmeticError", "Exception"),
    ("FloatingPointError", "ArithmeticError"),
    ("OverflowError", "ArithmeticError"),
    ("ZeroDivisionError", "ArithmeticError"),
    ("AssertionError", "Exception"),
    ("AttributeError", "Exception"),
    ("BufferError", "Exception"),
    ("EOFError", "Exception"),
    ("ImportError", "Exception"),
    ("ModuleNotFoundError", "ImportError"),
    ("LookupError", "Exception"),
    ("IndexError", "LookupError"),
    ("KeyError", "LookupError"),
    ("MemoryError", "Exception"),
    ("NameError", "Exception"),
    ("UnboundLocalError", "NameError"),
    ("OSError", "Exception"),
    ("BlockingIOError", "OSError"),
    ("ChildProcessError", "OSError"),
    ("ConnectionError", "OSError"),
    ("BrokenPipeError", "ConnectionError"),
    ("ConnectionAbortedError", "ConnectionError"),
    ("ConnectionRefusedError", "ConnectionError"),
    ("ConnectionResetError", "ConnectionError"),
    ("FileExistsError", "OSError"),
    ("FileNotFoundError", "OSError"),
    ("InterruptedError", "OSError"),
    ("IsADirectoryError", "OSError"),
    ("NotADirectoryError", "OSError"),
    ("PermissionError", "OSError"),
    ("ProcessLookupError", "OSError"),
    ("TimeoutError", "OSError"),
    ("ReferenceError", "Exception"),
    ("RuntimeError", "Exception"),
    ("NotImplementedError", "RuntimeError"),
    ("RecursionError", "RuntimeError"),
    ("SyntaxError", "Exception"),
    ("IndentationError", "SyntaxError"),
    ("TabError", "IndentationError"),
    ("SystemError", "Exception"),
    ("TypeError", "Exception"),
    ("ValueError", "Exception"),
    ("UnicodeError", "ValueError"),
    ("UnicodeDecodeError", "UnicodeError"),
    ("UnicodeEncodeError", "UnicodeError"),
    ("Warning", "Exception"),
    ("DeprecationWarning", "Warning"),
    ("PendingDeprecationWarning", "Warning"),
    ("RuntimeWarning", "Warning"),
    ("SyntaxWarning", "Warning"),
    ("UserWarning", "Warning"),
    ("FutureWarning", "Warning"),
    ("ImportWarning", "Warning"),
    ("UnicodeWarning", "Warning"),
    ("BytesWarning", "Warning"),
    ("ResourceWarning", "Warning"),
];

impl PyVm {
    pub(crate) fn make_exceptions(&mut self) -> Res<()> {
        let root = self.kind_id(Kind::Exception);
        self.exceptions.insert("BaseException".to_string(), root);
        for (name, base) in CLASSES {
            self.make_exception_class(name, base, "builtins")?;
        }
        let all = self.exceptions.iter();
        let all: Vec<_> = all
            .map(|(name, id)| (name.clone(), PyVal::Handle(*id)))
            .collect();
        self.builtins.extend(all);
        for name in ["IOError", "EnvironmentError"] {
            let os = PyVal::Handle(self.exceptions["OSError"]);
            self.builtins.insert(name.to_string(), os);
        }
        Ok(())
    }

    pub(crate) fn make_exception_class(
        &mut self,
        name: &str,
        base: &str,
        module: &str,
    ) -> Res<ObjId> {
        let base = self.exceptions[base];
        let above = self.class(base).map_or(Vec::new(), |c| c.mro.clone());
        let text = Name::from(name);
        let id = self.alloc(HeapObj::Class(Box::new(PyClass {
            name: text.clone(),
            qualname: text,
            module: module.into(),
            bases: vec![base],
            mro: Vec::new(),
            meta: self.kind_id(Kind::Type),
            attrs: Attrs::default(),
            base: Kind::Exception,
            native: true,
            has: 0,
        })))?;
        if let Some(HeapObj::Class(class)) = self.heap.get_mut(id) {
            class.mro = std::iter::once(id).chain(above).collect();
        }
        self.exceptions.insert(name.to_string(), id);
        Ok(id)
    }

    /// The class of this name; the game has some that Python does not know.
    fn exception_class(&mut self, kind: &str) -> Res<ObjId> {
        match self.exceptions.get(kind) {
            Some(id) => Ok(*id),
            None => self.make_exception_class(kind, "Exception", "cs16"),
        }
    }

    pub(crate) fn exc_data(&self, args: Vec<PyVal>) -> Inner {
        Inner::Exc(Box::new(ExcData {
            args,
            cause: PyVal::None,
            context: PyVal::None,
            suppress: false,
            frames: Vec::new(),
        }))
    }

    pub(crate) fn new_exception(
        &mut self,
        kind: &str,
        args: Vec<PyVal>,
        frames: Vec<CallFrame>,
    ) -> Res {
        let class = self.exception_class(kind)?;
        let context = self.active_exc.clone().unwrap_or(PyVal::None);
        self.new_obj(HeapObj::Instance(PyInstance {
            class_id: class,
            attrs: Attrs::default(),
            dict: None,
            inner: Inner::Exc(Box::new(ExcData {
                args,
                cause: PyVal::None,
                context,
                suppress: false,
                frames,
            })),
        }))
    }

    pub(crate) fn exc(&self, value: &PyVal) -> Option<&ExcData> {
        match self.heap.of(value) {
            Some(HeapObj::Instance(PyInstance {
                inner: Inner::Exc(exc),
                ..
            })) => Some(exc),
            _ => None,
        }
    }

    fn exc_mut(&mut self, id: ObjId) -> Option<&mut ExcData> {
        match self.heap.get_mut(id) {
            Some(HeapObj::Instance(PyInstance {
                inner: Inner::Exc(exc),
                ..
            })) => Some(exc),
            _ => None,
        }
    }

    pub(crate) fn set_exc_args(&mut self, value: &PyVal, args: Vec<PyVal>) {
        if let PyVal::Handle(id) = value
            && let Some(exc) = self.exc_mut(*id)
        {
            exc.args = args;
        }
    }

    pub(crate) fn set_cause(&mut self, value: &PyVal, cause: PyVal) {
        if let PyVal::Handle(id) = value
            && let Some(exc) = self.exc_mut(*id)
        {
            exc.cause = cause;
            exc.suppress = true;
        }
    }

    fn is_exception_class(&self, value: &PyVal) -> Option<ObjId> {
        match (value, self.heap.of(value)) {
            (PyVal::Handle(id), Some(HeapObj::Class(class))) if class.base == Kind::Exception => {
                Some(*id)
            }
            _ => None,
        }
    }

    /// Whether `except class` is for this exception.
    pub(crate) fn catches(&mut self, exc: &PyVal, class: &PyVal) -> Res<bool> {
        if let PyVal::Tuple(all) = class {
            for one in all {
                if self.catches(exc, one)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        match self.is_exception_class(class) {
            Some(id) => Ok(self.is_subclass(self.class_of(exc), id)),
            None => Err(self.type_err(
                "catching classes that do not inherit from BaseException is not allowed",
            )),
        }
    }

    /// `raise exc from cause`.
    pub(crate) fn raise(
        &mut self,
        exc: Option<PyVal>,
        cause: Option<PyVal>,
        mut host: Host,
    ) -> Res<PyError> {
        let Some(exc) = exc else {
            return match self.active_exc.clone() {
                Some(exc) => Ok(self.error_of(&exc)),
                None => Err(self.runtime_err("RuntimeError", "No active exception to reraise")),
            };
        };
        let exc = match self.is_exception_class(&exc) {
            Some(class) => self.construct(class, Args::default(), host.as_deref_mut())?,
            None => exc,
        };
        if self.exc(&exc).is_none() {
            return Err(self.type_err("exceptions must derive from BaseException"));
        }
        let cause = match cause {
            Some(cause) => Some(match self.is_exception_class(&cause) {
                Some(class) => self.construct(class, Args::default(), host)?,
                None if cause.is_none() || self.exc(&cause).is_some() => cause,
                None => {
                    let why = "exception causes must derive from BaseException";
                    return Err(self.type_err(why));
                }
            }),
            None => None,
        };
        let frames = self.trace();
        let context = self.active_exc.clone().unwrap_or(PyVal::None);
        let PyVal::Handle(id) = exc else {
            return Err(self.type_err("exceptions must derive from BaseException"));
        };
        let itself = matches!(context, PyVal::Handle(other) if other == id);
        if let Some(data) = self.exc_mut(id) {
            if data.frames.is_empty() {
                data.frames = frames;
            }
            if !itself && !context.is_none() {
                data.context = context;
            }
            if let Some(cause) = cause {
                data.cause = cause;
                data.suppress = true;
            }
        }
        Ok(self.error_of(&exc))
    }

    /// The attributes that every exception has.
    pub(crate) fn exception_attr(&mut self, id: ObjId, name: &str) -> Res<Option<PyVal>> {
        let value = PyVal::Handle(id);
        let Some(exc) = self.exc(&value) else {
            return Ok(None);
        };
        let first = || exc.args.first().cloned().unwrap_or(PyVal::None);
        let class = self.class_of(&value);
        let native = self.class(class).is_some_and(|c| c.native);
        let is = |of: &str| {
            self.exceptions
                .get(of)
                .is_some_and(|of| self.is_subclass(class, *of))
        };
        Ok(Some(match name {
            "args" => {
                self.check_depth(&exc.args)?;
                PyVal::tuple(exc.args.clone())
            }
            "__cause__" => exc.cause.clone(),
            "__context__" => exc.context.clone(),
            "__suppress_context__" => PyVal::Bool(exc.suppress),
            "__traceback__" => PyVal::None,
            "value" if is("StopIteration") => first(),
            "code" if is("SystemExit") => first(),
            "errno" if is("OSError") => match exc.args.len() {
                0 | 1 => PyVal::None,
                _ => first(),
            },
            "strerror" if is("OSError") => exc.args.get(1).cloned().unwrap_or(PyVal::None),
            "filename" if is("OSError") => exc.args.get(2).cloned().unwrap_or(PyVal::None),
            "msg" if is("ImportError") || is("SyntaxError") => first(),
            "name" if is("ImportError") || is("NameError") || is("AttributeError") => {
                // The interpreter's own errors have it between quotes.
                let text = exc.args.first().and_then(PyVal::as_str).unwrap_or("");
                let from = match () {
                    () if is("AttributeError") => "has no attribute '",
                    () if text.starts_with("cannot import name '") => "' from '",
                    () if is("ImportError") => "No module named '",
                    () => "ame '",
                };
                let rest = text
                    .split_once(from)
                    .and_then(|(_, rest)| rest.split_once('\''));
                rest.map_or(PyVal::None, |(name, _)| PyVal::text(name))
            }
            "obj" if is("AttributeError") => PyVal::None,
            "path" if is("ImportError") => PyVal::None,
            // From before there were classes of exceptions here.
            "kind" if native => PyVal::Str(self.class_name(class)),
            "message" if native => PyVal::Str(self.exception_plain(&value)),
            _ => return Ok(None),
        }))
    }

    fn exception_plain(&self, value: &PyVal) -> String {
        self.val_to_str(value)
    }

    /// `true` if it is one of those.
    pub(crate) fn set_exception_attr(&mut self, id: ObjId, name: &str, value: &PyVal) -> Res<bool> {
        if self.exc_mut(id).is_none() {
            return Ok(false);
        }
        let args = match name {
            "args" => self.to_vec(value)?,
            _ => Vec::new(),
        };
        let Some(exc) = self.exc_mut(id) else {
            return Ok(false);
        };
        match name {
            "args" => exc.args = args,
            "__cause__" => {
                exc.cause = value.clone();
                exc.suppress = true;
            }
            "__context__" => exc.context = value.clone(),
            "__suppress_context__" => exc.suppress = matches!(value, PyVal::Bool(true)),
            "__traceback__" => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(crate) fn is_key_error(&self, class: ObjId) -> bool {
        self.exceptions
            .get("KeyError")
            .is_some_and(|key| self.is_subclass(class, *key))
    }

    /// `str(exc)` or `repr(exc)` without a `__str__` of its own.
    pub(crate) fn exception_text(
        &mut self,
        class: ObjId,
        args: &[PyVal],
        repr: bool,
        mut host: Host,
    ) -> Res<String> {
        for arg in args {
            let alone = args.len() == 1 && !repr && !self.is_key_error(class);
            self.prepare(arg, !alone, host.as_deref_mut())?;
        }
        let mut out = String::new();
        self.write_exception(class, args, repr, &mut Vec::new(), &mut out);
        Ok(out)
    }

    pub(crate) fn write_exception(
        &self,
        class: ObjId,
        args: &[PyVal],
        repr: bool,
        around: &mut Vec<ObjId>,
        out: &mut String,
    ) {
        if repr {
            out.push_str(&self.class_name(class));
            out.push('(');
            for (at, arg) in args.iter().enumerate() {
                if at > 0 {
                    out.push_str(", ");
                }
                self.write(arg, true, around, out);
            }
            out.push(')');
            return;
        }
        let of_os = |of: &ObjId| self.is_subclass(class, *of);
        match args {
            [] => {}
            [PyVal::Str(one)] if self.is_key_error(class) => write_text(one, out),
            [one] => self.write(one, self.is_key_error(class), around, out),
            [number, text, rest @ ..] if self.exceptions.get("OSError").is_some_and(of_os) => {
                out.push_str("[Errno ");
                self.write(number, false, around, out);
                out.push_str("] ");
                self.write(text, false, around, out);
                if let Some(file) = rest.first() {
                    out.push_str(": ");
                    self.write(file, true, around, out);
                }
            }
            all => self.write(&PyVal::tuple(all.to_vec()), true, around, out),
        }
    }

    /// The error with its text, for who has no exception objects.
    pub(crate) fn finish(&mut self, error: PyError, host: Host) -> PyError {
        let error = self.finished(error, host);
        self.drop_the_rest(&error);
        error
    }

    fn finished(&mut self, error: PyError, host: Host) -> PyError {
        let PyError::Runtime {
            kind,
            message,
            frames,
            value,
        } = error
        else {
            return error;
        };
        let Some(exc) = value.0.clone() else {
            return PyError::Runtime {
                kind,
                message,
                frames,
                value,
            };
        };
        let text = match self.text_of(&exc, false, host) {
            Ok(text) => text,
            Err(PyError::Runtime { .. }) => "<exception str() failed>".to_string(),
            Err(worse) => return worse,
        };
        PyError::Runtime {
            kind,
            message: text,
            frames,
            // It is over: nobody can catch it any more, and its object may go.
            value: crate::error::Raised(None),
        }
    }
}
