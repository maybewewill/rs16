//! Natives on what all plugin runtimes share: dictionaries, vaults, admin flags; and the plain
//! float operations.

use cs_mod_api::services::LANG_SERVER;

use crate::files::unix_now;
use crate::natives::AmxxHostState;
use crate::natives_modules::{format_amxx_flags, parse_amxx_flags};
use crate::strings::{strtof, strtol};
use crate::table::StateFn;
use crate::vm::{AmxError, PawnVm, float_round};

type Res = Result<i32, AmxError>;

fn put(vm: &mut PawnVm, p: i32, out: usize, s: &str) -> Res {
    let addr = vm.param(p, out)?;
    let max = vm.param(p, out + 1)?.max(0) as usize;
    Ok(vm.set_bytes(addr, s.as_bytes(), max)? as i32)
}

fn slot_of(id: i32) -> Option<u8> {
    (1..=32).contains(&id).then(|| (id - 1) as u8)
}

impl AmxxHostState {
    fn key_index(&self, key: &str) -> Option<usize> {
        self.lang_keys.iter().position(|k| k == key)
    }

    fn has_translation(&self, key: &str) -> bool {
        let svc = self.services.lock();
        svc.lang
            .available_languages()
            .iter()
            .any(|l| svc.lang.lookup_key(l, key).is_some())
    }

    fn load_dictionary(&mut self, name: &str) -> bool {
        let below = format!("addons/amxmodx/data/lang/{name}");
        let found = self.fs().read(&below).or_else(|| {
            let mut dirs = self.lang_search_dirs.iter();
            dirs.find_map(|d| std::fs::read(d.join(name)).ok())
        });
        let mut svc = self.services.lock();
        svc.lang.mark_dictionary_loaded(name);
        let Some(bytes) = found else {
            return false;
        };
        let text = String::from_utf8_lossy(&bytes);
        if name.ends_with(".toml") {
            svc.lang.load_toml_str(&text);
        } else {
            svc.lang.load_amxx_txt_str(&text);
        }
        true
    }
}

/// The vault argument must be a handle of `nvault_open`.
fn vault(s: &AmxxHostState, vm: &PawnVm, p: i32) -> Res {
    let handle = vm.param(p, 1)?;
    if s.services.lock().nvault.vault_entries(handle).is_none() {
        return Err(AmxError::Native(format!("Invalid vault id: {handle}")));
    }
    Ok(handle)
}

fn cmp(a: f32, b: f32) -> i32 {
    if a > b {
        1
    } else if a < b {
        -1
    } else {
        0
    }
}

fn arith(vm: &PawnVm, p: i32, f: fn(f32, f32) -> f32) -> Res {
    Ok(f(vm.param_f32(p, 1)?, vm.param_f32(p, 2)?).to_bits() as i32)
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    // lang.inc
    ("get_statsnum", |s, _, _| {
        Ok(s.services.lock().leaderboards.count("csx") as i32)
    }),
    ("get_langsnum", |s, _, _| {
        Ok(s.services.lock().lang.available_languages().len() as i32)
    }),
    ("get_lang", |s, vm, p| {
        let i = vm.param(p, 1)?;
        let code = {
            let svc = s.services.lock();
            let list = svc.lang.available_languages();
            usize::try_from(i)
                .ok()
                .and_then(|i| list.get(i).map(|l| l.to_string()))
        };
        let out = vm.param(p, 2)?;
        vm.set_bytes(out, code.unwrap_or_default().as_bytes(), 2)?;
        Ok(1)
    }),
    ("register_dictionary", |s, vm, p| {
        Ok(i32::from(s.load_dictionary(&vm.param_string(p, 1)?)))
    }),
    ("lang_exists", |s, vm, p| {
        let name = vm.param_string(p, 1)?;
        let svc = s.services.lock();
        Ok(i32::from(
            svc.lang.available_languages().contains(&name.as_str()),
        ))
    }),
    ("CreateLangKey", |s, vm, p| {
        let key = vm.param_string(p, 1)?;
        let i = s.key_index(&key).unwrap_or_else(|| {
            s.lang_keys.push(key);
            s.lang_keys.len() - 1
        });
        Ok(i as i32)
    }),
    ("GetLangTransKey", |s, vm, p| {
        let key = vm.param_string(p, 1)?;
        if let Some(i) = s.key_index(&key) {
            return Ok(i as i32);
        }
        if !s.has_translation(&key) {
            return Ok(-1);
        }
        s.lang_keys.push(key);
        Ok(s.lang_keys.len() as i32 - 1)
    }),
    ("AddTranslation", |s, vm, p| {
        let i = vm.param(p, 2)?;
        let Some(key) = usize::try_from(i).ok().and_then(|i| s.lang_keys.get(i)) else {
            return Err(AmxError::Native(format!("Invalid language key: {i}")));
        };
        let (lang, text) = (vm.param_string(p, 1)?, vm.param_string(p, 3)?);
        s.services.lock().lang.insert(&lang, key.clone(), text);
        Ok(1)
    }),
    ("LookupLangKey", |s, vm, p| {
        let key = vm.param_string(p, 3)?;
        // `const &id`: a language string is allowed as well.
        let addr = vm.param(p, 4)?;
        let id = vm.read_cell(addr)?;
        let text = if id == LANG_SERVER || slot_of(id).is_some() {
            s.translation(slot_of(id), &key)
        } else {
            let lang = vm.get_amx_string(addr)?;
            let svc = s.services.lock();
            svc.lang.lookup_key(&lang, &key).map(str::to_string)
        };
        match text {
            Some(t) => {
                put(vm, p, 1, &t)?;
                Ok(1)
            }
            None => Ok(0),
        }
    }),
    ("SetGlobalTransTarget", |s, vm, p| {
        s.global_lang_target = vm.param(p, 1)?;
        Ok(1)
    }),
    // nvault.inc
    ("nvault_open", |s, vm, p| {
        let name = vm.param_string(p, 1)?;
        // The name was a file name in the original.
        if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            return Ok(-1);
        }
        Ok(s.services.lock().nvault.open(&name))
    }),
    ("nvault_get", |s, vm, p| {
        let handle = vault(s, vm, p)?;
        let key = vm.param_string(p, 2)?;
        let value = {
            let svc = s.services.lock();
            svc.nvault.get(handle, &key).unwrap_or("").to_string()
        };
        match vm.param_count(p)? {
            2 => Ok(strtol(value.as_bytes(), 10).0),
            3 => {
                let out = vm.param(p, 3)?;
                vm.write_cell(out, strtof(value.as_bytes()).0.to_bits() as i32)?;
                Ok(1)
            }
            _ => {
                // The length is one of the `any:...`, so it comes by reference.
                let max = vm.read_cell(vm.param(p, 4)?)?.max(0) as usize;
                let out = vm.param(p, 3)?;
                Ok(vm.set_bytes(out, value.as_bytes(), max)? as i32)
            }
        }
    }),
    ("nvault_lookup", |s, vm, p| {
        let handle = vault(s, vm, p)?;
        let key = vm.param_string(p, 2)?;
        let found = {
            let svc = s.services.lock();
            svc.nvault
                .lookup(handle, &key)
                .map(|(v, t)| (v.to_string(), t))
        };
        let Some((value, time)) = found else {
            return Ok(0);
        };
        put(vm, p, 3, &value)?;
        let out = vm.param(p, 5)?;
        vm.write_cell(out, time as i32)?;
        Ok(1)
    }),
    ("nvault_set", |s, vm, p| {
        let handle = vault(s, vm, p)?;
        let (key, value) = (vm.param_string(p, 2)?, vm.param_string(p, 3)?);
        let ok = s.services.lock().nvault.set(handle, key, value, unix_now());
        Ok(i32::from(ok))
    }),
    ("nvault_pset", |s, vm, p| {
        let handle = vault(s, vm, p)?;
        let (key, value) = (vm.param_string(p, 2)?, vm.param_string(p, 3)?);
        Ok(i32::from(s.services.lock().nvault.pset(handle, key, value)))
    }),
    ("nvault_touch", |s, vm, p| {
        let handle = vault(s, vm, p)?;
        let key = vm.param_string(p, 2)?;
        let time = match vm.param_or(p, 3, -1)? {
            -1 => unix_now(),
            t => i64::from(t),
        };
        let nvault = &mut s.services.lock().nvault;
        let value = nvault.get(handle, &key).unwrap_or("").to_string();
        Ok(i32::from(nvault.set(handle, key, value, time)))
    }),
    ("nvault_remove", |s, vm, p| {
        let handle = vault(s, vm, p)?;
        let key = vm.param_string(p, 2)?;
        Ok(i32::from(s.services.lock().nvault.remove(handle, &key)))
    }),
    ("nvault_prune", |s, vm, p| {
        let handle = vault(s, vm, p)?;
        let (from, to) = (i64::from(vm.param(p, 2)?), i64::from(vm.param(p, 3)?));
        Ok(s.services.lock().nvault.prune(handle, from, to) as i32)
    }),
    ("nvault_close", |s, vm, p| {
        let handle = vault(s, vm, p)?;
        Ok(i32::from(s.services.lock().nvault.close(handle)))
    }),
    // Admin flags; `set_user_flags` adds to what the player has.
    ("get_user_flags", |s, vm, p| match vm.param(p, 1)? {
        // The server console may do everything.
        0 => Ok(-1),
        id => match slot_of(id) {
            Some(slot) => Ok(s.effective_user_flags(slot)),
            None => Err(AmxError::Native(format!("Invalid player id {id}"))),
        },
    }),
    ("set_user_flags", |s, vm, p| {
        if let Some(slot) = slot_of(vm.param(p, 1)?) {
            s.add_user_flags(slot, vm.param_or(p, 2, -1)?);
        }
        Ok(1)
    }),
    ("remove_user_flags", |s, vm, p| {
        if let Some(slot) = slot_of(vm.param(p, 1)?) {
            s.remove_user_flags(slot, vm.param_or(p, 2, -1)?);
        }
        Ok(1)
    }),
    ("read_flags", |_, vm, p| {
        Ok(parse_amxx_flags(&vm.param_string(p, 1)?))
    }),
    ("get_flags", |_, vm, p| {
        let text = format_amxx_flags(vm.param(p, 1)?);
        put(vm, p, 2, &text)
    }),
    ("is_dedicated_server", |_, _, _| Ok(1)),
    ("is_linux_server", |_, _, _| {
        Ok(i32::from(cfg!(target_os = "linux")))
    }),
    ("is_jit_enabled", |_, _, _| Ok(0)),
    ("is_amd64_server", |_, _, _| Ok(0)),
    ("get_amxx_verstring", |_, vm, p| put(vm, p, 1, AMXX_VERSION)),
    // Output that needs no player.
    ("server_print", |s, vm, p| {
        let text = s.format_str(vm, p, 1, 2, None)?;
        s.print_console(&text);
        Ok(text.len() as i32)
    }),
    ("server_cmd", |s, vm, p| {
        let text = s.format_str(vm, p, 1, 2, None)?;
        let n = text.len() as i32;
        s.pending_server_cmds.push(text);
        Ok(n)
    }),
    // float.inc
    ("float", |_, vm, p| {
        Ok((vm.param(p, 1)? as f32).to_bits() as i32)
    }),
    ("floatround", |_, vm, p| {
        Ok(float_round(vm.param_f32(p, 1)?, vm.param_or(p, 2, 0)?))
    }),
    ("floatadd", |_, vm, p| arith(vm, p, |a, b| a + b)),
    ("floatsub", |_, vm, p| arith(vm, p, |a, b| a - b)),
    ("floatmul", |_, vm, p| arith(vm, p, |a, b| a * b)),
    ("floatdiv", |_, vm, p| {
        if vm.param_f32(p, 2)? == 0.0 {
            return Err(AmxError::DivideByZero);
        }
        arith(vm, p, |a, b| a / b)
    }),
    ("floatpower", |_, vm, p| arith(vm, p, f32::powf)),
    ("floatsqroot", |_, vm, p| {
        let f = vm.param_f32(p, 1)?;
        if f < 0.0 {
            return Err(AmxError::Raised(26, String::new()));
        }
        Ok(f.sqrt().to_bits() as i32)
    }),
    ("floatabs", |_, vm, p| {
        Ok(vm.param_f32(p, 1)?.abs().to_bits() as i32)
    }),
    ("floatcmp", |_, vm, p| {
        Ok(cmp(vm.param_f32(p, 1)?, vm.param_f32(p, 2)?))
    }),
];

/// What `get_amxx_verstring` and `amxx version` say: the version whose natives these are.
pub(crate) const AMXX_VERSION: &str = "1.10.0.5484";
