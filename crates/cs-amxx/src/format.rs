//! `format` rules of AMX Mod X (`amxmodx/format.cpp`): byte strings, `%L` / `%l` translations,
//! `%n` / `%N` player names.

use cs_mod_api::services::{LANG_PLAYER, LANG_SERVER};

use crate::natives::AmxxHostState;
use crate::vm::{AmxError, PawnVm, fitting};

const MAX_TRANSLATION_DEPTH: u8 = 4;

/// What `%n`, `%N` and the language lookups need to know about a client.
#[derive(Debug, Clone, Default)]
pub(crate) struct PlayerIdent {
    pub name: String,
    pub authid: String,
    pub team: String,
    pub userid: i32,
}

#[derive(Default)]
struct Spec {
    left: bool,
    zero: bool,
    width: usize,
    prec: Option<usize>,
}

impl Spec {
    fn put(&self, out: &mut Vec<u8>, body: &[u8], numeric: bool) {
        let pad = self.width.saturating_sub(body.len());
        if self.left {
            out.extend_from_slice(body);
            out.resize(out.len() + pad, b' ');
        } else if self.zero && numeric {
            let sign = usize::from(body.first() == Some(&b'-'));
            out.extend_from_slice(&body[..sign]);
            out.resize(out.len() + pad, b'0');
            out.extend_from_slice(&body[sign..]);
        } else {
            out.resize(out.len() + pad, b' ');
            out.extend_from_slice(body);
        }
    }
}

struct Args<'a> {
    vm: &'a PawnVm,
    base: i32,
    count: usize,
    next: usize,
}

impl Args<'_> {
    /// The address passed for the next `any:...` argument.
    fn addr(&mut self) -> Result<i32, AmxError> {
        if self.next > self.count {
            return Err(AmxError::Params(format!(
                "String formatted incorrectly - parameter {} (total {})",
                self.next, self.count
            )));
        }
        let a = self.vm.param(self.base, self.next)?;
        self.next += 1;
        Ok(a)
    }

    fn cell(&mut self) -> Result<i32, AmxError> {
        let a = self.addr()?;
        self.vm.read_cell(a)
    }
}

impl AmxxHostState {
    /// Formats parameter `fmt` of a native with the arguments from `first` on. `target` is the
    /// player that `LANG_PLAYER` stands for.
    pub(crate) fn format(
        &self,
        vm: &PawnVm,
        params_addr: i32,
        fmt: usize,
        first: usize,
        target: Option<u8>,
    ) -> Result<Vec<u8>, AmxError> {
        let template = vm.get_bytes(vm.param(params_addr, fmt)?)?;
        self.format_template(vm, &template, params_addr, first, target)
    }

    /// Like [`Self::format`] with a template that is not a parameter (`vformat`).
    pub(crate) fn format_template(
        &self,
        vm: &PawnVm,
        template: &[u8],
        params_addr: i32,
        first: usize,
        target: Option<u8>,
    ) -> Result<Vec<u8>, AmxError> {
        let mut args = Args {
            vm,
            base: params_addr,
            count: vm.param_count(params_addr)?,
            next: first,
        };
        let mut out = Vec::with_capacity(template.len() + 32);
        self.format_into(&mut out, template, &mut args, target, 0)?;
        Ok(out)
    }

    pub(crate) fn format_str(
        &self,
        vm: &PawnVm,
        params_addr: i32,
        fmt: usize,
        first: usize,
        target: Option<u8>,
    ) -> Result<String, AmxError> {
        let bytes = self.format(vm, params_addr, fmt, first, target)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Language code of a `%L` index: `None` when the argument is not an index but a string.
    fn lang_of_index(&self, index: i32, target: Option<u8>) -> Option<String> {
        let slot = match index {
            LANG_SERVER => None,
            LANG_PLAYER => target,
            1..=32 => Some((index - 1) as u8),
            _ => return None,
        };
        Some(self.services.lock().lang.player_lang(slot).to_string())
    }

    /// Text of a dictionary key for the player (`None`: the server's language).
    pub(crate) fn translation(&self, slot: Option<u8>, key: &str) -> Option<String> {
        let svc = self.services.lock();
        let lang = svc.lang.player_lang(slot).to_string();
        svc.lang.lookup_key(&lang, key).map(str::to_string)
    }

    fn translate(&self, lang: &str, key: &str) -> String {
        let svc = self.services.lock();
        svc.lang
            .lookup_key(lang, key)
            .map_or_else(|| format!("ML_NOTFOUND: {key}"), str::to_string)
    }

    fn format_into(
        &self,
        out: &mut Vec<u8>,
        fmt: &[u8],
        args: &mut Args<'_>,
        target: Option<u8>,
        depth: u8,
    ) -> Result<(), AmxError> {
        let mut it = fmt.iter().copied().peekable();
        while let Some(b) = it.next() {
            if b != b'%' {
                out.push(b);
                continue;
            }
            let mut spec = Spec::default();
            while let Some(f @ (b'-' | b'0')) = it.peek().copied() {
                spec.left |= f == b'-';
                spec.zero |= f == b'0';
                it.next();
            }
            while let Some(d @ b'0'..=b'9') = it.peek().copied() {
                spec.width = (spec.width * 10 + usize::from(d - b'0')).min(4096);
                it.next();
            }
            if it.peek() == Some(&b'.') {
                it.next();
                let mut p = 0;
                while let Some(d @ b'0'..=b'9') = it.peek().copied() {
                    p = (p * 10 + usize::from(d - b'0')).min(4096);
                    it.next();
                }
                spec.prec = Some(p);
            }
            let Some(kind) = it.next() else {
                out.push(b'%');
                break;
            };
            match kind {
                b's' => {
                    let mut s = args.vm.get_bytes(args.addr()?)?;
                    s.truncate(fitting(&s, spec.prec.unwrap_or(usize::MAX)));
                    spec.put(out, &s, false);
                }
                // A string held by a trie, an array or the engine is passed as a handle.
                b'a' => {
                    let handle = args.cell()?;
                    let s = self.containers.handle_string(handle).ok_or_else(|| {
                        AmxError::Native("Invalid vector string handle provided".to_string())
                    })?;
                    spec.put(out, &s, false);
                }
                b'd' | b'i' => spec.put(out, args.cell()?.to_string().as_bytes(), true),
                b'u' => spec.put(out, (args.cell()? as u32).to_string().as_bytes(), true),
                b'x' => spec.put(out, format!("{:x}", args.cell()?).as_bytes(), true),
                b'X' => spec.put(out, format!("{:X}", args.cell()?).as_bytes(), true),
                b'b' => spec.put(out, format!("{:b}", args.cell()?).as_bytes(), true),
                b'f' => {
                    let f = f32::from_bits(args.cell()? as u32);
                    let text = if f.is_nan() {
                        "NaN".to_string()
                    } else {
                        format!("{:.*}", spec.prec.unwrap_or(6), f64::from(f))
                    };
                    spec.put(out, text.as_bytes(), true);
                }
                b'v' => {
                    let a = args.addr()?;
                    let mut text = String::new();
                    for i in 0..3 {
                        let f = f32::from_bits(args.vm.read_cell(a + i * 4)? as u32);
                        let sep = if i == 0 { "" } else { " " };
                        text.push_str(&format!("{sep}{:.*}", spec.prec.unwrap_or(2), f64::from(f)));
                    }
                    spec.put(out, text.as_bytes(), false);
                }
                b'c' => out.push(args.cell()? as u8),
                b'n' | b'N' => {
                    let id = args.cell()?;
                    let text = self.player_text(id, kind == b'N')?;
                    spec.put(out, text.as_bytes(), false);
                }
                b'L' | b'l' => {
                    let lang = if kind == b'l' {
                        self.lang_of_index(self.global_lang_target, target)
                    } else {
                        let a = args.addr()?;
                        match self.lang_of_index(args.vm.read_cell(a)?, target) {
                            Some(l) => Some(l),
                            None => Some(args.vm.get_amx_string(a)?),
                        }
                    };
                    let key = args.vm.get_amx_string(args.addr()?)?;
                    let text = self.translate(lang.as_deref().unwrap_or("en"), &key);
                    if depth < MAX_TRANSLATION_DEPTH {
                        self.format_into(out, text.as_bytes(), args, target, depth + 1)?;
                    } else {
                        out.extend_from_slice(text.as_bytes());
                    }
                }
                other => out.push(other),
            }
        }
        Ok(())
    }

    /// `%n`: the name, `%N`: the `name<userid><authid><team>` of the server log. 0 is the server.
    fn player_text(&self, id: i32, full: bool) -> Result<String, AmxError> {
        if id == 0 {
            return Ok(if full {
                "Console<0><Console><Console>".to_string()
            } else {
                "Console".to_string()
            });
        }
        let p = usize::try_from(id - 1)
            .ok()
            .and_then(|i| self.players.get(i))
            .ok_or_else(|| AmxError::Native(format!("Client index {id} is invalid")))?;
        Ok(if full {
            format!("{}<{}><{}><{}>", p.name, p.userid, p.authid, p.team)
        } else {
            p.name.clone()
        })
    }
}
