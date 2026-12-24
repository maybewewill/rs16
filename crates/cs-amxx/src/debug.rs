//! The debug tables the compiler puts behind a plugin (`amxdbg.c`), and AMXX's error numbers.

use crate::amxxfile::AmxError;

const DBG_MAGIC: u16 = 0xF1EF;
const HEADER: usize = 22;
/// `iFUNCTN` of `amxdbg.h`.
const IDENT_FUNCTION: u8 = 9;

#[derive(Debug)]
struct Function {
    name: String,
    start: u32,
    end: u32,
}

/// Source names and lines by code address.
#[derive(Debug, Default)]
pub(crate) struct DebugInfo {
    files: Vec<(u32, String)>,
    lines: Vec<(u32, i32)>,
    functions: Vec<Function>,
}

struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.b.split_first_chunk::<N>()?;
        self.b = rest;
        Some(*head)
    }

    fn u16(&mut self) -> Option<u16> {
        self.bytes().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }

    fn name(&mut self) -> Option<String> {
        let n = self.b.iter().position(|&c| c == 0)?;
        let s = String::from_utf8_lossy(&self.b[..n]).into_owned();
        self.b = &self.b[n + 1..];
        Some(s)
    }
}

impl DebugInfo {
    /// `None` when the bytes hold no complete debug tables.
    pub(crate) fn parse(b: &[u8]) -> Option<Self> {
        let mut head = Reader { b };
        head.u32()?;
        if head.u16()? != DBG_MAGIC {
            return None;
        }
        head.u32()?; // versions and flags
        let (files, lines, symbols) = (head.u16()?, head.u16()?, head.u16()?);
        let mut r = Reader {
            b: b.get(HEADER..)?,
        };
        let mut out = Self::default();
        for _ in 0..files {
            out.files.push((r.u32()?, r.name()?));
        }
        for _ in 0..lines {
            out.lines.push((r.u32()?, r.u32()? as i32));
        }
        for _ in 0..symbols {
            r.u32()?;
            r.u16()?;
            let (start, end) = (r.u32()?, r.u32()?);
            let [ident, _class] = r.bytes()?;
            let dims = r.u16()?;
            let name = r.name()?;
            for _ in 0..dims {
                r.u16()?;
                r.u32()?;
            }
            if ident == IDENT_FUNCTION {
                out.functions.push(Function { name, start, end });
            }
        }
        Some(out)
    }

    pub(crate) fn file(&self, addr: u32) -> Option<&str> {
        let i = self.files.partition_point(|f| f.0 <= addr);
        self.files.get(i.checked_sub(1)?).map(|f| f.1.as_str())
    }

    /// Line number as an editor counts it.
    pub(crate) fn line(&self, addr: u32) -> Option<i32> {
        let i = self.lines.partition_point(|l| l.0 <= addr);
        self.lines.get(i.checked_sub(1)?).map(|l| l.1 + 1)
    }

    pub(crate) fn function(&self, addr: u32) -> Option<&str> {
        self.functions
            .iter()
            .find(|f| (f.start..f.end).contains(&addr))
            .map(|f| f.name.as_str())
    }
}

/// One line of a call trace.
#[derive(Debug, Clone, Default)]
pub(crate) struct TraceLine {
    pub line: i32,
    pub function: String,
    pub file: String,
}

impl AmxError {
    /// The `AMX_ERR_*` number.
    pub fn number(&self) -> i32 {
        match self {
            Self::Exit(_) => 1,
            Self::Assert => 2,
            Self::StackErr => 3,
            Self::Bounds => 4,
            Self::MemoryAccess => 5,
            Self::InvalidInstruction(_) => 6,
            Self::StackLow => 7,
            Self::HeapLow => 8,
            Self::Callback => 9,
            Self::Native(_) => 10,
            Self::DivideByZero => 11,
            Self::Sleep => 12,
            Self::InvalidState => 13,
            Self::OutOfMemory => 16,
            Self::Format(_) | Self::Decompress(_) => 17,
            Self::Version(_) => 18,
            Self::InvalidNative(_) | Self::NotFound(_) => 19,
            Self::InvalidIndex => 20,
            Self::Params(_) => 25,
            // The original has no limit on instructions and would hang.
            Self::FuelExhausted => 26,
            Self::Raised(n, _) => *n,
        }
    }

    /// The original's words for an error number (`GenericError`).
    pub(crate) fn text_of(number: i32) -> &'static str {
        match number {
            1 => "forced exit",
            2 => "assertion failed",
            3 => "stack error",
            4 => "index out of bounds",
            5 => "memory access",
            6 => "invalid instruction",
            7 => "stack low",
            8 => "heap low",
            9 => "callback",
            10 => "native error",
            11 => "divide",
            12 => "sleep",
            13 => "invalid access state",
            16 => "out of memory",
            17 => "bad file format",
            18 => "bad file version",
            19 => "function not found",
            20 => "invalid entry point",
            21 => "debugger cannot run",
            22 => "plugin un-initialized",
            23 => "userdata table full",
            24 => "JIT failed to initialize",
            25 => "parameter error",
            26 => "domain error",
            _ => "unknown error",
        }
    }

    /// What the native had to say about it.
    pub(crate) fn detail(&self) -> Option<&str> {
        match self {
            Self::Native(m) | Self::Params(m) | Self::Raised(_, m) if !m.is_empty() => Some(m),
            _ => None,
        }
    }
}
