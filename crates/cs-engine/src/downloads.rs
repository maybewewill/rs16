//! Server-side resource download serving (`dlfile`, `sv_allowdownload`, `sv_downloadurl`),
//! `mp_consistency` enforcement (`clc_fileconsistency`), and custom player spray uploads/caching
//! (`!MD5<hex>`, `svc_customization`).
//!
//! Ported from ReHLDS `rehlds/engine/sv_user.cpp` and `rehlds/engine/sv_upld.cpp` (GPL-3,
//! read 2026-11-25).

use std::collections::{BTreeMap, HashMap};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

use cs_assets::hpak::{HpakArchive, HpakResource, validate_spray_wad};
use cs_assets::hpak_console;
use cs_proto48::bitbuf::{MsgReader, MsgWriter};
use cs_proto48::compress::{compress_bz2, decompress_stream};
use cs_proto48::crypto::{com_munge, com_unmunge, md5_digest, md5_digest_hex};
use cs_proto48::messages::{
    CustomizationMsg, ResourceEntry, write_svc_customization, write_svc_filetxferfailed,
    write_svc_resourcelocation, write_svc_stufftext,
};

use crate::client::{ClientState, SignonStage};
use crate::console::ConsoleOutcome;
use crate::game::GameDll;
use crate::precache::ForceUnmodified;
use crate::server::Server;
use crate::signon::write_sendres_stage_with_consistency;

/// Resource flag: custom resource carrying MD5 (`RES_CUSTOM`).
pub const RES_CUSTOM: u8 = 0x04;
/// Resource flag: already requested from server (`RES_REQUESTED`).
pub const RES_REQUESTED: u8 = 0x08;
/// Resource flag: enforce `mp_consistency` check (`RES_CHECKFILE`, `swds.dll:0x1021cb9b`).
pub const RES_CHECKFILE: u8 = 0x80;

/// Bits per resource index in `clc_fileconsistency` (`SV_ParseConsistencyResponse`,
/// `sv_user.cpp:173` — 12 bits, whereas `SV_SendConsistencyList` writes 10 bits).
pub const CONSISTENCY_RESPONSE_INDEX_BITS: u32 = 12;

/// Server file storage abstraction for `dlfile` NetChan transfers and consistency hashing.
pub trait ServerFileProvider: Send {
    fn read_file(&self, rel_path: &str) -> Option<Vec<u8>>;

    /// Returns the file size in bytes for `svc_resourcelist` (`COM_FileSize`), avoiding full
    /// file reads when the backing store supports metadata queries.
    fn file_size(&self, rel_path: &str) -> Option<u32> {
        self.read_file(rel_path).map(|b| b.len() as u32)
    }

    fn md5(&self, rel_path: &str) -> Option<[u8; 16]> {
        self.read_file(rel_path).map(|b| md5_digest(&b))
    }

    fn studio_bounds(&self, rel_path: &str) -> Option<([f32; 3], [f32; 3])> {
        self.read_file(rel_path)
            .and_then(|b| cs_assets::mdl::studio_bounds(&b))
    }
}

/// Validates that a client `dlfile` path cannot escape the game directory or fetch executables/configs
/// (`SV_IsSafeFileToDownload` + strict allowlist matching client `is_safe_to_download`).
pub fn is_safe_server_download(path: &str) -> bool {
    if path.is_empty()
        || path.len() > 255
        || path.contains('\\')
        || path.contains('\0')
        || path.starts_with('/')
        || path.contains(':')
        || path.contains("..")
    {
        return false;
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == "." || *p == "..")
    {
        return false;
    }
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "cfg"
            | "rc"
            | "exe"
            | "dll"
            | "so"
            | "dylib"
            | "bat"
            | "cmd"
            | "vbs"
            | "ini"
            | "log"
            | "lst"
            | "sys"
    ) {
        return false;
    }
    if parts.len() == 1 {
        return ext == "wad";
    }
    let top = parts[0].to_ascii_lowercase();
    if top == "sound" && ext == "mp3" {
        return true;
    }
    matches!(
        top.as_str(),
        "models" | "sound" | "sprites" | "maps" | "gfx" | "events" | "resource" | "overviews"
    ) && matches!(
        ext.as_str(),
        "mdl" | "wav" | "spr" | "bsp" | "tga" | "bmp" | "sc" | "txt" | "res"
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConsistencyRule {
    ExactFile { md5: [u8; 16] },
    ModelSameBounds { mins: [f32; 3], maxs: [f32; 3] },
    ModelSpecifyBounds { mins: [f32; 3], maxs: [f32; 3] },
    ModelSpecifyBoundsIfAvail { mins: [f32; 3], maxs: [f32; 3] },
}

impl ConsistencyRule {
    pub fn encode_reserved(&self, spawn_count: u32) -> Option<[u8; 32]> {
        let mut buf = [0u8; 32];
        let (kind, mins, maxs) = match *self {
            Self::ExactFile { .. } => return None,
            Self::ModelSameBounds { mins, maxs } => (1u8, mins, maxs),
            Self::ModelSpecifyBounds { mins, maxs } => (2u8, mins, maxs),
            Self::ModelSpecifyBoundsIfAvail { mins, maxs } => (3u8, mins, maxs),
        };
        buf[0] = kind;
        for a in 0..3 {
            buf[1 + a * 4..5 + a * 4].copy_from_slice(&mins[a].to_le_bytes());
            buf[13 + a * 4..17 + a * 4].copy_from_slice(&maxs[a].to_le_bytes());
        }
        com_munge(&mut buf, spawn_count as i32);
        Some(buf)
    }
}

/// Applies registered `ConsistencyRule`s to `resources` and returns sorted 10-bit resource list
/// indices to check.
pub fn attach_consistency_rules(
    resources: &mut [ResourceEntry],
    rules: &BTreeMap<String, ConsistencyRule>,
    spawn_count: u32,
) -> Vec<u16> {
    let mut indices = Vec::new();
    for (idx, r) in resources.iter_mut().enumerate() {
        if idx >= (1 << 10) {
            break;
        }
        let lookup = if r.res_type == crate::precache::res_type::SOUND {
            format!("sound/{}", r.filename)
        } else {
            r.filename.clone()
        };
        if let Some(rule) = rules
            .get(&lookup.to_ascii_lowercase())
            .or_else(|| rules.get(&r.filename.to_ascii_lowercase()))
        {
            r.flags |= RES_CHECKFILE;
            match rule {
                ConsistencyRule::ExactFile { md5 } => {
                    r.md5 = Some(*md5);
                    r.reserved = None;
                }
                _ => {
                    r.reserved = rule.encode_reserved(spawn_count);
                }
            }
            indices.push(idx as u16);
        }
    }
    indices
}

fn bounds_exceed(cmins: [f32; 3], cmaxs: [f32; 3], mins: [f32; 3], maxs: [f32; 3]) -> bool {
    for a in 0..3 {
        if !cmins[a].is_finite() || !cmaxs[a].is_finite() {
            return true;
        }
        if cmins[a] < mins[a] || cmaxs[a] > maxs[a] {
            return true;
        }
    }
    false
}

/// Verifies a client's `clc_fileconsistency` payload against `expected_indices` and `rules`
/// (`SV_ParseConsistencyResponse`, ReHLDS `rehlds/engine/sv_user.cpp:148-246`).
pub fn verify_consistency_response(
    raw_payload: &[u8],
    spawn_count: u32,
    resources: &[ResourceEntry],
    expected_indices: &[u16],
    rules: &BTreeMap<String, ConsistencyRule>,
) -> Result<(), String> {
    if raw_payload.is_empty() {
        return Err("Invalid length".into());
    }
    let mut buf = raw_payload.to_vec();
    com_unmunge(&mut buf, spawn_count as i32);
    let mut r = MsgReader::new(&buf);
    r.start_bit_reading();
    let mut seen_count = 0usize;
    let mut offending: Option<String> = None;

    while r.read_one_bit() {
        let idx = r.read_bits(CONSISTENCY_RESPONSE_INDEX_BITS) as usize;
        let Some(res) = resources.get(idx) else {
            return Err("Bad file data".into());
        };
        if !expected_indices.contains(&(idx as u16)) {
            return Err("Bad file data".into());
        }
        let lookup = if res.res_type == crate::precache::res_type::SOUND {
            format!("sound/{}", res.filename)
        } else {
            res.filename.clone()
        };
        let rule = rules
            .get(&lookup.to_ascii_lowercase())
            .or_else(|| rules.get(&res.filename.to_ascii_lowercase()))
            .ok_or_else(|| "Bad file data".to_string())?;

        match rule {
            ConsistencyRule::ExactFile { md5 } => {
                let got_hash = r.read_bits(32);
                let expected = u32::from_le_bytes([md5[0], md5[1], md5[2], md5[3]]);
                if got_hash != expected {
                    offending = Some(res.filename.clone());
                }
            }
            ConsistencyRule::ModelSameBounds { mins, maxs } => {
                let cmins = [
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                ];
                let cmaxs = [
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                ];
                if cmins != *mins || cmaxs != *maxs {
                    offending = Some(res.filename.clone());
                }
            }
            ConsistencyRule::ModelSpecifyBounds { mins, maxs } => {
                let cmins = [
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                ];
                let cmaxs = [
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                ];
                if bounds_exceed(cmins, cmaxs, *mins, *maxs) {
                    offending = Some(res.filename.clone());
                }
            }
            ConsistencyRule::ModelSpecifyBoundsIfAvail { mins, maxs } => {
                let cmins = [
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                ];
                let cmaxs = [
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                    f32::from_bits(r.read_bits(32)),
                ];
                let sentinel = cmins == [-1.0; 3] && cmaxs == [-1.0; 3];
                if !sentinel && bounds_exceed(cmins, cmaxs, *mins, *maxs) {
                    offending = Some(res.filename.clone());
                }
            }
        }
        seen_count += 1;
    }
    if seen_count != expected_indices.len() {
        return Err("Bad file data".into());
    }
    if let Some(file) = offending {
        return Err(format!(
            "Bad file Server is enforcing file consistency for {file}"
        ));
    }
    Ok(())
}

/// Server-side cache of validated client custom sprays (`!MD5<hex>`, `SV_CreateCustomizationList`
/// in `sv_upld.cpp`) with optional `custom.hpk` (`HPAK`) persistence.
#[derive(Debug, Default)]
pub struct CustomizationStore {
    sprays: HashMap<[u8; 16], Vec<u8>>,
    order: Vec<[u8; 16]>,
    by_slot: BTreeMap<u8, CustomizationMsg>,
    #[cfg(not(target_arch = "wasm32"))]
    hpk_path: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    hpk_dir: Option<PathBuf>,
}

impl CustomizationStore {
    pub fn contains_md5(&self, md5: &[u8; 16]) -> bool {
        self.sprays.contains_key(md5)
    }

    pub fn spray_count(&self) -> usize {
        self.sprays.len()
    }

    pub fn get_spray(&self, md5: &[u8; 16]) -> Option<&[u8]> {
        self.sprays.get(md5).map(Vec::as_slice)
    }

    pub fn get_by_md5_filename(&self, filename: &str) -> Option<&[u8]> {
        let hex_str = filename.strip_prefix("!MD5")?.trim();
        // A player sends this name: with other letters in it, two bytes need not be two letters.
        if hex_str.len() != 32 || !hex_str.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut md5 = [0u8; 16];
        for (i, slot) in md5.iter_mut().enumerate() {
            *slot = u8::from_str_radix(&hex_str[i * 2..i * 2 + 2], 16).ok()?;
        }
        self.get_spray(&md5)
    }

    fn insert_cached(&mut self, md5: [u8; 16], data: Vec<u8>) {
        if self.sprays.contains_key(&md5) {
            self.order.retain(|m| m != &md5);
        } else if self.sprays.len() >= 256
            && let Some(oldest) = self.order.first().copied()
        {
            self.order.remove(0);
            self.sprays.remove(&oldest);
        }
        self.sprays.insert(md5, data);
        self.order.push(md5);
    }

    pub fn remove_by_md5(&mut self, md5: &[u8; 16]) -> bool {
        self.order.retain(|m| m != md5);
        self.sprays.remove(md5).is_some()
    }

    /// Loads valid custom sprays from raw `HPAK` (`.hpk`) archive bytes, skipping entries whose
    /// MD5 or WAD3 spray payload fails validation.
    pub fn load_hpk_bytes(&mut self, data: &[u8], max_spray_bytes: usize) -> Result<usize, String> {
        let archive = HpakArchive::parse(data).map_err(|e| e.to_string())?;
        let mut loaded = 0usize;
        for lump in archive.lumps {
            let actual_md5 = md5_digest(&lump.data);
            if actual_md5 != lump.resource.md5 {
                tracing::warn!("Bogus data retrieved from custom.hpk, skipping entry");
                continue;
            }
            if validate_spray_wad(&lump.data, max_spray_bytes).is_err() {
                tracing::warn!("Invalid spray WAD in custom.hpk, skipping entry");
                continue;
            }
            self.insert_cached(actual_md5, lump.data);
            loaded += 1;
        }
        Ok(loaded)
    }

    /// Serializes cached sprays into `HPAK` v1 archive bytes. Returns `Ok(None)` when empty.
    /// When `max_bytes` is `Some(cap)`, retains the newest entries that fit within `cap`.
    pub fn to_hpk_bytes(&self, max_bytes: Option<usize>) -> Result<Option<Vec<u8>>, String> {
        if self.order.is_empty() {
            return Ok(None);
        }
        let mut selected: Vec<([u8; 16], &[u8])> = Vec::new();
        let mut est_bytes = cs_assets::hpak::HPAK_HEADER_BYTES + 4;
        for md5 in self.order.iter().rev() {
            let Some(data) = self.sprays.get(md5) else {
                continue;
            };
            let entry_cost = data.len() + cs_assets::hpak::HPAK_LUMP_BYTES;
            if let Some(cap) = max_bytes
                && est_bytes.saturating_add(entry_cost) > cap
            {
                break;
            }
            est_bytes = est_bytes.saturating_add(entry_cost);
            selected.push((*md5, data.as_slice()));
        }
        selected.reverse();
        let mut archive = HpakArchive::default();
        for (md5, data) in selected {
            let res = HpakResource {
                filename: format!("!MD5{}", md5_digest_hex(&md5)),
                res_type: crate::precache::res_type::DECAL,
                index: 0,
                download_size: data.len() as u32,
                flags: RES_CUSTOM,
                md5,
                reserved: [0u8; 32],
            };
            archive
                .insert(res, data.to_vec())
                .map_err(|e| e.to_string())?;
        }
        if archive.lumps.is_empty() {
            return Ok(None);
        }
        archive.to_bytes().map(Some).map_err(|e| e.to_string())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_hpk_path(&mut self, path: PathBuf) {
        if self.hpk_dir.is_none()
            && let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            self.hpk_dir = Some(parent.to_path_buf());
        }
        self.hpk_path = Some(path);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_hpk_dir(&mut self, dir: PathBuf) {
        self.hpk_dir = Some(dir);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn hpk_path(&self) -> Option<&Path> {
        self.hpk_path.as_deref()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn hpk_dir(&self) -> Option<&Path> {
        self.hpk_dir.as_deref()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_hpk_file(&mut self, path: &Path, max_spray_bytes: usize) -> Result<usize, String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("failed reading {}: {e}", path.display()))?;
        self.load_hpk_bytes(&bytes, max_spray_bytes)
    }

    /// Clears all cached custom sprays from memory (used when `HPAK_CheckSize` deletes `custom.hpk`).
    pub fn clear(&mut self) {
        self.sprays.clear();
        self.order.clear();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_hpk_file(&self, path: &Path, max_mb: f32) -> Result<bool, String> {
        match self.to_hpk_bytes(None)? {
            Some(bytes) => {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    let _ = std::fs::create_dir_all(parent);
                }
                std::fs::write(path, &bytes)
                    .map_err(|e| format!("failed writing {}: {e}", path.display()))?;
                if max_mb.is_finite() && max_mb > 0.0 {
                    let limit_bytes = f64::from(max_mb) * 1_000_000.0;
                    if (bytes.len() as f64) >= limit_bytes {
                        tracing::warn!(
                            "Server: Size of {} > {:.6} MB, deleting.",
                            path.display(),
                            max_mb
                        );
                        let _ = std::fs::remove_file(path);
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            None => {
                if path.exists() {
                    let _ = std::fs::remove_file(path);
                }
                Ok(false)
            }
        }
    }

    pub fn register_spray(
        &mut self,
        player_slot: u8,
        expected_md5: Option<[u8; 16]>,
        data: Vec<u8>,
        max_bytes: usize,
    ) -> Result<CustomizationMsg, String> {
        validate_spray_wad(&data, max_bytes).map_err(|e| e.to_string())?;
        let actual_md5 = md5_digest(&data);
        if let Some(exp) = expected_md5
            && exp != actual_md5
        {
            return Err("uploaded spray MD5 mismatch".into());
        }
        let name = format!("!MD5{}", md5_digest_hex(&actual_md5));
        let msg = CustomizationMsg {
            player: player_slot,
            res_type: crate::precache::res_type::DECAL,
            filename: name,
            index: 0,
            download_size: data.len() as u32,
            flags: RES_CUSTOM,
            md5: Some(actual_md5),
        };
        self.insert_cached(actual_md5, data);
        self.by_slot.insert(player_slot, msg.clone());
        Ok(msg)
    }

    pub fn record_existing_for_slot(
        &mut self,
        player_slot: u8,
        md5: [u8; 16],
    ) -> Option<CustomizationMsg> {
        let data = self.sprays.get(&md5)?;
        let msg = CustomizationMsg {
            player: player_slot,
            res_type: crate::precache::res_type::DECAL,
            filename: format!("!MD5{}", md5_digest_hex(&md5)),
            index: 0,
            download_size: data.len() as u32,
            flags: 4,
            md5: Some(md5),
        };
        self.by_slot.insert(player_slot, msg.clone());
        Some(msg)
    }

    pub fn remove_slot(&mut self, player_slot: u8) {
        self.by_slot.remove(&player_slot);
    }

    pub fn active_customizations(&self) -> impl Iterator<Item = &CustomizationMsg> {
        self.by_slot.values()
    }
}

/// Maximum size of a client-uploaded custom decal spray (GoldSrc `tempdecal.wad` limit).
pub const MAX_CUSTOM_SPRAY_BYTES: usize = 65536;
/// Files a client may ask for on one map: more than a map can name, with 512 sounds and as many
/// models and other files, all of them missing.
pub const MAX_ASKED_FILES: usize = 2048;
/// Files a client may ask for per second once it asked for [`MAX_ASKED_FILES`] at once.
pub(crate) const FILE_ASKS_PER_SEC: f64 = 80.0;
/// Asked files looked up per datagram of a client: those that are not here take no time to send.
const LOOKED_UP_AT_ONCE: usize = 64;
/// Maximum file size served via NetChan `dlfile`, whatever `sv_filetransfermaxsize` allows.
pub const MAX_SERVER_DLFILE_BYTES: usize = 64 * 1024 * 1024;

/// Bytes [`PackedFiles`] keeps before it starts over.
const MAX_PACKED_BYTES: usize = 64 * 1024 * 1024;

/// The bzip2 bodies of the files sent so far, so that each is packed once. The original keeps
/// them on disk as `NAME.ztmp` next to the file.
#[derive(Default)]
pub(crate) struct PackedFiles {
    /// Per path, in small letters since a player may write it in many ways: a hash of the file it
    /// was made from, and the body where packing helped.
    files: std::collections::HashMap<String, (u64, Option<Vec<u8>>)>,
    held: usize,
}

impl PackedFiles {
    /// The packed form of `bytes`, the contents of the file `path`; `None` when it is not
    /// smaller.
    fn get(&mut self, path: &str, bytes: &[u8]) -> Option<Vec<u8>> {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let hash = hasher.finish();
        let path = path.to_ascii_lowercase();
        if let Some((of, packed)) = self.files.get(&path)
            && *of == hash
        {
            return packed.clone();
        }
        let packed = compress_bz2(bytes, bytes.len());
        let len = packed.as_ref().map_or(0, Vec::len);
        if self.held + len > MAX_PACKED_BYTES {
            self.files.clear();
            self.held = 0;
        }
        self.held += len;
        if let Some((_, Some(old))) = self.files.insert(path, (hash, packed.clone())) {
            self.held -= old.len();
        }
        packed
    }
}

impl<G: GameDll> Server<G> {
    /// The installed file provider, if any.
    pub fn file_provider(&self) -> Option<&dyn ServerFileProvider> {
        self.file_provider.as_deref()
    }

    /// Installs the server-side file provider used for `dlfile` transfers and consistency checks.
    pub fn set_file_provider(&mut self, provider: Box<dyn ServerFileProvider>) {
        self.file_provider = Some(provider);
        self.map_consistency_rules = None;
        self.base_resource_list = None;
    }

    /// Registers a `mp_consistency` rule for `filename` (e.g. `"models/p_ak47.mdl"` or `"sprites/smoke.spr"`).
    pub fn set_consistency_rule(&mut self, filename: impl Into<String>, rule: ConsistencyRule) {
        self.consistency_rules
            .insert(filename.into().to_ascii_lowercase(), rule);
        self.map_consistency_rules = None;
    }

    /// `SV_TransferConsistencyInfo`: the rules of this map, with the MD5 or the bounds of the
    /// server's own files.
    ///
    /// A file the server does not have is not asked for, unlike the original: that stops the
    /// server for a missing sprite or model (`Mod_ForName` with `crash`, swds.dll
    /// `0x101e3dd8`), and asks for any other missing file with a checksum of 0
    /// (`0x1021d2ff`..`0x1021d354`), which no client that has the file can answer.
    fn map_rules(&mut self) -> &BTreeMap<String, ConsistencyRule> {
        if self
            .map_consistency_rules
            .as_ref()
            .is_none_or(|(count, _)| *count != self.spawn_count)
        {
            let mut rules = self.consistency_rules.clone();
            let files = self.file_provider.as_deref();
            for (name, force) in self.precache.forced() {
                let rule = match *force {
                    ForceUnmodified::ExactFile => files
                        .and_then(|f| f.md5(name))
                        .map(|md5| ConsistencyRule::ExactFile { md5 }),
                    ForceUnmodified::ModelSameBounds => files
                        .and_then(|f| f.studio_bounds(name))
                        .map(|(mins, maxs)| ConsistencyRule::ModelSameBounds { mins, maxs }),
                    ForceUnmodified::ModelSpecifyBounds { mins, maxs } => {
                        Some(ConsistencyRule::ModelSpecifyBounds { mins, maxs })
                    }
                    ForceUnmodified::ModelSpecifyBoundsIfAvail { mins, maxs } => {
                        Some(ConsistencyRule::ModelSpecifyBoundsIfAvail { mins, maxs })
                    }
                };
                if let Some(rule) = rule {
                    rules.entry(name.to_ascii_lowercase()).or_insert(rule);
                }
            }
            self.map_consistency_rules = Some((self.spawn_count, rules));
        }
        &self
            .map_consistency_rules
            .as_ref()
            .expect("made just above")
            .1
    }

    pub fn clear_consistency_rules(&mut self) {
        self.consistency_rules.clear();
        self.map_consistency_rules = None;
    }

    pub fn customization_store(&self) -> &CustomizationStore {
        &self.customizations
    }

    pub fn resource_cache(&self) -> &[ResourceEntry] {
        &self.resource_cache
    }

    pub fn customization_store_mut(&mut self) -> &mut CustomizationStore {
        &mut self.customizations
    }

    /// Configures persistent `custom.hpk` storage, enforces `HPAK_CheckSize` (`swds.dll:0x101c7900`),
    /// and loads any valid cached sprays already on disk.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_custom_hpk_path(&mut self, path: PathBuf) -> Result<usize, String> {
        self.customizations.set_hpk_path(path.clone());
        let max_mb = self.effective_hpk_maxsize();
        if path.exists() {
            if max_mb > 0.0
                && let Ok(meta) = std::fs::metadata(&path)
                && (meta.len() as f64) >= f64::from(max_mb) * 1_000_000.0
            {
                tracing::warn!(
                    "Server: Size of {} > {:.6} MB, deleting.",
                    path.display(),
                    max_mb
                );
                let _ = std::fs::remove_file(&path);
                return Ok(0);
            }
            self.customizations
                .load_hpk_file(&path, MAX_CUSTOM_SPRAY_BYTES)
        } else {
            Ok(0)
        }
    }

    /// Sets the base directory used by `hpklist`/`hpkextract`/`hpkremove`/`hpkval`
    /// and `cvarlist log`/`cmdlist log`.
    /// Sets the writable game directory used for `hpkextract`, `cvarlist log`, `cmdlist log`,
    /// `logs/LMMDDNNN.log`, and `writeid`/`writeip` (`banned.cfg`/`listip.cfg`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_hpk_dir(&mut self, dir: PathBuf) {
        self.logger.set_log_root(dir.clone());
        self.customizations.set_hpk_dir(dir);
    }

    /// Returns `hpk_maxsize`, clamping negative values to `0` as in `HPAK_CheckSize`
    /// (`swds.dll:0x101c792e..0x101c794c`).
    #[cfg(not(target_arch = "wasm32"))]
    fn effective_hpk_maxsize(&mut self) -> f32 {
        let max_mb = self.cvars.get_f32("hpk_maxsize");
        if !max_mb.is_finite() || max_mb == 0.0 {
            return 0.0;
        }
        if max_mb < 0.0 {
            tracing::warn!("hpk_maxsize < 0, setting to 0");
            self.cvars.set("hpk_maxsize", "0");
            return 0.0;
        }
        max_mb
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn persist_custom_hpk(&mut self) {
        let Some(path) = self.customizations.hpk_path().map(Path::to_path_buf) else {
            return;
        };
        let max_mb = self.effective_hpk_maxsize();
        match self.customizations.save_hpk_file(&path, max_mb) {
            Ok(true) => {}
            Ok(false) => {
                // `HPAK_CheckSize` deleted the archive once it reached `hpk_maxsize * 1_000_000`.
                self.customizations.clear();
            }
            Err(err) => tracing::warn!(%err, "failed persisting custom.hpk"),
        }
    }

    /// What the map has precached, with the sizes of the files. They are read once per map
    /// (`spawn_count`) and not at every join (`GAP-272`).
    pub(crate) fn base_resources(&mut self) -> Vec<ResourceEntry> {
        if let Some((spawn_count, cached)) = &self.base_resource_list
            && *spawn_count == self.spawn_count
        {
            return cached.clone();
        }
        let list = self.precache.resource_list(&|path| {
            self.file_provider
                .as_ref()
                .and_then(|p| p.file_size(path))
                .unwrap_or(0)
        });
        self.base_resource_list = Some((self.spawn_count, list.clone()));
        list
    }

    pub(crate) fn on_stage_sendres(&mut self, slot: u8) {
        let dlurl = self.cvars.get_str("sv_downloadurl").trim().to_string();
        let mut resources = self.base_resources();
        // Retail `swds.dll:0x1021cb10..0x1021cb6a` (`SV_SendConsistencyList`): exempt singleplayer
        // (`maxclients == 1`) and HLTV proxies (`host_client->proxy != 0`, `*hltv\1`) from
        // `mp_consistency` checks so HLTV proxies can sign on without submitting `clc_fileconsistency`.
        let consistency_exempt = self.is_proxy(slot) || self.cfg.max_clients <= 1;
        // The bounds go into the resource list of every client, whether it is asked or not
        // (`SV_TransferConsistencyInfo` runs once, when the map starts).
        let spawn_count = self.spawn_count;
        let mut consistency =
            attach_consistency_rules(&mut resources, self.map_rules(), spawn_count);
        if consistency_exempt || self.cvars.get_f32("mp_consistency") == 0.0 {
            consistency.clear();
        }
        let mut w = MsgWriter::new();
        if !dlurl.is_empty() {
            let mut end = dlurl.len().min(255);
            while !dlurl.is_char_boundary(end) {
                end -= 1;
            }
            write_svc_resourcelocation(&mut w, &dlurl[..end]);
        }
        write_sendres_stage_with_consistency(&mut w, self.spawn_count, &resources, &consistency);
        // Preserve non-exempt `RES_CHECKFILE` flags in `resource_cache` if a proxy joins alongside
        // normal players verifying consistency.
        if !consistency_exempt || self.resource_cache.is_empty() {
            self.resource_cache = resources;
        }
        let index = usize::from(slot);
        let client = &mut self.clients[index];
        client.expected_consistency = consistency;
        client.consistency_verified = client.expected_consistency.is_empty();
        client.chan.create_fragments(w.as_slice());
        client.state = ClientState::Signon(SignonStage::AwaitSpawn);
    }

    /// `dlfile`: the file waits for those asked for before it, so that the server holds one file
    /// for a player and not all of a map. A file asked for twice is sent twice, as by the original
    /// (hw.dll `0x10206a60`): a map's list often names a sound or a model that the map uses, the
    /// game's client then has it down twice and waits for both.
    pub(crate) fn handle_dlfile(&mut self, slot: u8, argv: &[String]) {
        let Some(path) = argv.get(1).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            return;
        };
        let customization = path.starts_with("!MD5");
        if !customization && !is_safe_server_download(path) {
            self.refuse_file(slot, path);
            return;
        }
        let client = &mut self.clients[usize::from(slot)];
        if client.asked_files.len() >= MAX_ASKED_FILES || client.files_promised >= MAX_ASKED_FILES {
            self.refuse_file(slot, path);
            return;
        }
        // The files of other players come and go as long as the map runs: they do not count.
        client.files_promised += usize::from(!customization);
        client.asked_files.push_back(path.to_string());
        self.send_asked_files(slot);
    }

    /// Tells the client in `slot` that it does not get the file `path`.
    fn refuse_file(&mut self, slot: u8, path: &str) {
        let mut w = MsgWriter::new();
        write_svc_filetxferfailed(&mut w, path);
        self.clients[usize::from(slot)]
            .chan
            .write_reliable(w.as_slice());
    }

    /// Starts the next file the client in `slot` asked for when the one before it has arrived.
    pub(crate) fn send_asked_files(&mut self, slot: u8) {
        for _ in 0..LOOKED_UP_AT_ONCE {
            let client = &mut self.clients[usize::from(slot)];
            if client.is_free() || client.chan.is_sending_a_file() {
                return;
            }
            let Some(path) = client.asked_files.pop_front() else {
                return;
            };
            self.send_file(slot, &path);
        }
    }

    /// The time for the sign-on does not run while files arrive: `file_piece` says that a piece
    /// of one was on its way before the datagram that was just accepted. A client that fetches
    /// from `sv_downloadurl` shows nothing of it here; as long as it acknowledges what it is sent
    /// it may take its time, as in the original, which only drops clients that say nothing
    /// (`SV_CheckTimeouts`).
    pub(crate) fn note_download(&mut self, slot: u8, file_piece: bool) {
        let client = &self.clients[usize::from(slot)];
        if client.chan.is_reliable_in_flight() {
            return;
        }
        let elsewhere = client.state == ClientState::Signon(SignonStage::AwaitSpawn)
            && !self.cvars.get_str("sv_downloadurl").trim().is_empty();
        if file_piece || elsewhere {
            self.clients[usize::from(slot)].signon_since = self.real_time;
        }
    }

    fn send_file(&mut self, slot: u8, path: &str) {
        if self.cvars.get_f32("sv_allowdownload") <= 0.0 {
            self.refuse_file(slot, path);
            return;
        }
        let has_fastdl = !self.cvars.get_str("sv_downloadurl").trim().is_empty();
        if has_fastdl && self.cvars.get_f32("sv_allow_dlfile") <= 0.0 && !path.starts_with("!MD5") {
            self.refuse_file(slot, path);
            return;
        }
        // A file that is too big is not even read: a player may ask for it again and again.
        let max = f64::from(self.cvars.get_f32("sv_filetransfermaxsize"));
        let max = max.min(MAX_SERVER_DLFILE_BYTES as f64);
        let files = self.file_provider.as_ref();
        if !path.starts_with("!MD5")
            && is_safe_server_download(path)
            && let Some(len) = files.and_then(|p| p.file_size(path))
            && f64::from(len) > max
        {
            tracing::warn!(slot, path, len, "file is too big to transfer");
            self.refuse_file(slot, path);
            return;
        }
        let payload = if path.starts_with("!MD5") {
            self.customizations
                .get_by_md5_filename(path)
                .map(|b| b.to_vec())
        } else if is_safe_server_download(path) {
            self.file_provider.as_ref().and_then(|p| p.read_file(path))
        } else {
            None
        };
        let Some(bytes) = payload.filter(|b| !b.is_empty()) else {
            self.refuse_file(slot, path);
            return;
        };
        // `Netchan_CreateFileFragments` (hw.dll `0x101db790`) looks at the size of files only;
        // a customization is sent from memory and packed whatever the cvar says.
        let packed = if path.starts_with("!MD5") {
            compress_bz2(&bytes, bytes.len())
        } else {
            if bytes.len() as f64 > max {
                tracing::warn!(slot, path, len = bytes.len(), "file is too big to transfer");
                self.refuse_file(slot, path);
                return;
            }
            if self.cvars.get_f32("sv_filetransfercompression") != 0.0 {
                self.packed_files.get(path, &bytes)
            } else {
                None
            }
        };
        if !self.clients[usize::from(slot)].chan.create_file_fragments(
            path,
            &bytes,
            packed.as_deref(),
        ) {
            self.refuse_file(slot, path);
        }
    }

    pub(crate) fn handle_file_consistency(&mut self, slot: u8, payload: &[u8]) {
        if self.cvars.get_f32("mp_consistency") <= 0.0 {
            return;
        }
        let expected = self.clients[usize::from(slot)].expected_consistency.clone();
        if expected.is_empty() {
            self.clients[usize::from(slot)].consistency_verified = true;
            return;
        }
        let verdict = {
            self.map_rules();
            let rules = self.map_consistency_rules.as_ref().map(|(_, r)| r);
            verify_consistency_response(
                payload,
                self.spawn_count,
                &self.resource_cache,
                &expected,
                rules.unwrap_or(&self.consistency_rules),
            )
        };
        match verdict {
            Ok(()) => {
                self.clients[usize::from(slot)].consistency_verified = true;
            }
            Err(reason) => {
                self.kick(slot, &reason);
            }
        }
    }

    pub(crate) fn stage_spawn_check_consistency(&mut self, slot: u8) -> bool {
        if self.cvars.get_f32("mp_consistency") > 0.0 {
            let client = &self.clients[usize::from(slot)];
            if !client.expected_consistency.is_empty() && !client.consistency_verified {
                self.kick(slot, "Bad file Server is enforcing file consistency");
                return false;
            }
        }
        true
    }

    pub(crate) fn replay_customizations_to(&mut self, slot: u8) {
        let msgs: Vec<CustomizationMsg> = self
            .customizations
            .active_customizations()
            .cloned()
            .collect();
        if msgs.is_empty() {
            return;
        }
        let mut w = MsgWriter::new();
        for msg in &msgs {
            write_svc_customization(&mut w, msg);
        }
        self.clients[usize::from(slot)]
            .chan
            .write_reliable(w.as_slice());
    }

    pub(crate) fn handle_clc_resourcelist(&mut self, slot: u8, entries: &[ResourceEntry]) {
        // hw.dll `0x1021a360`: what comes after the first `sv_uploadmaxcount` does not count.
        let most = self.cvars.get_f32("sv_uploadmaxcount");
        let entries = if most > 0.0 {
            &entries[..entries.len().min(most as usize)]
        } else {
            entries
        };
        let Some(entry) = entries
            .iter()
            .find(|e| e.res_type == crate::precache::res_type::DECAL && (e.flags & 4) != 0)
        else {
            return;
        };
        let Some(md5) = entry.md5 else {
            return;
        };
        if self.customizations.contains_md5(&md5) {
            if let Some(msg) = self.customizations.record_existing_for_slot(slot, md5) {
                self.broadcast_customization(&msg);
            }
            return;
        }
        if self.cvars.get_f32("sv_allowupload") > 0.0 {
            let client = &mut self.clients[usize::from(slot)];
            client.expected_spray_md5 = Some(md5);
            let mut w = MsgWriter::new();
            write_svc_stufftext(&mut w, "upload\n");
            client.chan.write_reliable(w.as_slice());
        }
    }

    pub(crate) fn handle_incoming_file_stream(&mut self, slot: u8, stream: &[u8]) {
        if self.cvars.get_f32("sv_allowupload") <= 0.0 {
            return;
        }
        let Some((name, raw)) = parse_uploaded_customization(stream, MAX_CUSTOM_SPRAY_BYTES) else {
            tracing::warn!(slot, "ignored malformed incoming client file stream");
            return;
        };
        if !name.starts_with("!MD5") {
            tracing::warn!(slot, %name, "rejected non-customization upload");
            return;
        }
        let expected_md5 = self.clients[usize::from(slot)].expected_spray_md5.take();
        match self
            .customizations
            .register_spray(slot, expected_md5, raw, MAX_CUSTOM_SPRAY_BYTES)
        {
            Ok(msg) => {
                #[cfg(not(target_arch = "wasm32"))]
                self.persist_custom_hpk();
                self.broadcast_customization(&msg);
            }
            Err(err) => tracing::warn!(slot, %err, "rejected invalid custom spray upload"),
        }
    }

    fn broadcast_customization(&mut self, msg: &CustomizationMsg) {
        let mut w = MsgWriter::new();
        write_svc_customization(&mut w, msg);
        let bytes = w.into_bytes();
        for client in &mut self.clients {
            if client.state == ClientState::Active && !client.fake {
                client.chan.write_reliable(&bytes);
            }
        }
    }

    fn read_hpk_bytes(&self, hpk_name: &str) -> Option<Vec<u8>> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = self.resolve_hpk_disk_path(hpk_name)
            && path.exists()
        {
            return std::fs::read(&path).ok();
        }
        if let Some(bytes) = self
            .file_provider
            .as_ref()
            .and_then(|p| p.read_file(hpk_name))
        {
            return Some(bytes);
        }
        if hpk_name.eq_ignore_ascii_case("custom.hpk")
            && let Ok(Some(bytes)) = self.customizations.to_hpk_bytes(None)
        {
            return Some(bytes);
        }
        None
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn resolve_hpk_disk_path(&self, hpk_name: &str) -> Option<PathBuf> {
        if let Some(p) = self.customizations.hpk_path()
            && p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(hpk_name))
        {
            return Some(p.to_path_buf());
        }
        self.customizations.hpk_dir().map(|d| d.join(hpk_name))
    }

    /// `hpklist <hpkname>` (`swds.dll:0x101c86f0`, `0x102b55b8..0x102b5624`).
    pub(crate) fn console_hpklist(&self, args: &[String]) -> ConsoleOutcome {
        let Some(raw) = args.first() else {
            return ConsoleOutcome::Output("Usage:  hpklist <hpkname>\n".into());
        };
        let Some(name) = server_hpk_name(raw) else {
            return ConsoleOutcome::Output(format!("Invalid HPAK name: {raw}\n"));
        };
        let bytes = self.read_hpk_bytes(&name);
        ConsoleOutcome::Output(hpak_console::list(&name, bytes.as_deref(), DIGEST))
    }

    /// `hpkval <hpkname>` (`swds.dll:0x101c9690`, `0x102b5748..0x102b57ec`).
    pub(crate) fn console_hpkval(&self, args: &[String]) -> ConsoleOutcome {
        let Some(raw) = args.first() else {
            return ConsoleOutcome::Output("Usage:  hpkval hpkname\n".into());
        };
        let Some(name) = server_hpk_name(raw) else {
            return ConsoleOutcome::Output(format!("Invalid HPAK name: {raw}\n"));
        };
        let bytes = self.read_hpk_bytes(&name);
        ConsoleOutcome::Output(hpak_console::validate(&name, bytes.as_deref(), DIGEST))
    }

    /// `hpkremove <hpk> <index>` (`swds.dll:0x101c8e90`, `0x102b5504..0x102b5724`).
    pub(crate) fn console_hpkremove(&mut self, args: &[String]) -> ConsoleOutcome {
        let [raw_name, raw_idx] = args else {
            return ConsoleOutcome::Output("Usage:  hpkremove <hpk> <index>\n".into());
        };
        let Some(name) = server_hpk_name(raw_name) else {
            return ConsoleOutcome::Output(format!("Invalid HPAK name: {raw_name}\n"));
        };
        let idx: i32 = raw_idx.trim().parse().unwrap_or(0);
        let bytes = self.read_hpk_bytes(&name);
        let removal = hpak_console::remove(&name, idx, bytes.as_deref());
        if let Some(md5) = removal.removed
            && name.eq_ignore_ascii_case("custom.hpk")
        {
            self.customizations.remove_by_md5(&md5);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(file) = &removal.file
            && let Some(path) = self.resolve_hpk_disk_path(&name)
        {
            match file {
                Some(new) => {
                    if std::fs::write(&path, new).is_err() {
                        return ConsoleOutcome::Output(format!("ERROR: couldn't create {name}.\n"));
                    }
                }
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        ConsoleOutcome::Output(removal.text)
    }

    /// `hpkextract <hpkname> [all | single index]` (`swds.dll:0x101c7e20`, `0x102b5820..0x102b58e8`).
    ///
    /// Retail `HPAK_Extract_f` parses `single index` as **0-based** (`0x101c7e99`, `0x101c805b`),
    /// prints 1-based `i + 1` (`0x101c80e4`), and writes `hpklmps/lmp%04i.wad` with 0-based `i`
    /// (`0x101c8145`).
    pub(crate) fn console_hpkextract(&self, args: &[String]) -> ConsoleOutcome {
        let [raw_name, target] = args else {
            return ConsoleOutcome::Output(
                "Usage:  hpkextract hpkname [all | single index]\n".into(),
            );
        };
        let Some(name) = server_hpk_name(raw_name) else {
            return ConsoleOutcome::Output(format!("Invalid HPAK name: {raw_name}\n"));
        };
        let bytes = self.read_hpk_bytes(&name);
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let (mut out, files) = hpak_console::extract(&name, target, bytes.as_deref());
        #[cfg(not(target_arch = "wasm32"))]
        if !files.is_empty()
            && let Some(dir) = self.customizations.hpk_dir().map(|d| d.join("hpklmps"))
        {
            let _ = std::fs::create_dir_all(&dir);
            for (file, data) in &files {
                if std::fs::write(dir.join(file), data).is_err() {
                    out.push_str(&format!("Error creating lump file hpklmps/{file}\n"));
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = files;
        ConsoleOutcome::Output(out)
    }
}

const DIGEST: hpak_console::Digest = hpak_console::Digest {
    of: md5_digest,
    hex: md5_digest_hex,
};

/// A dedicated server's `hpk*` asks for a name.
fn server_hpk_name(raw: &str) -> Option<String> {
    (!raw.trim().is_empty())
        .then(|| hpak_console::file_name(raw))
        .flatten()
}

fn parse_uploaded_customization(stream: &[u8], max_bytes: usize) -> Option<(String, Vec<u8>)> {
    let mut pos = 0usize;
    let mut cstr = || -> Option<String> {
        let rest = stream.get(pos..)?;
        let end = rest.iter().position(|&b| b == 0)?;
        let s = String::from_utf8_lossy(&rest[..end]).into_owned();
        pos += end + 1;
        Some(s)
    };
    let name = cstr()?;
    let compressor = cstr()?;
    let size_bytes = stream.get(pos..pos + 4)?;
    let declared =
        u32::from_le_bytes([size_bytes[0], size_bytes[1], size_bytes[2], size_bytes[3]]) as usize;
    pos += 4;
    if declared == 0 || declared > max_bytes {
        return None;
    }
    let body = &stream[pos..];
    let data = if compressor.eq_ignore_ascii_case("bz2") {
        let mut framed = b"BZ2\0".to_vec();
        framed.extend_from_slice(body);
        decompress_stream(&framed, declared).ok()?
    } else {
        body.to_vec()
    };
    (data.len() == declared).then_some((name, data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_proto48::bitbuf::MsgWriter;

    #[test]
    fn safe_server_download_blocks_traversal_and_executables() {
        assert!(is_safe_server_download("maps/de_dust2.bsp"));
        assert!(is_safe_server_download("models/player/gign/gign.mdl"));
        assert!(is_safe_server_download("cs_dust.wad"));
        assert!(is_safe_server_download("sound/ambience/wind.mp3"));

        assert!(!is_safe_server_download("server.cfg"));
        assert!(!is_safe_server_download("../cstrike/server.cfg"));
        assert!(!is_safe_server_download("/etc/passwd"));
        assert!(!is_safe_server_download("models/bad.dll"));
        assert!(!is_safe_server_download("C:/secret.txt"));
    }

    #[test]
    fn consistency_rule_accepts_exact_and_bounds_and_rejects_mismatch() {
        let hash = [0xAAu8; 16];
        let mut rules = BTreeMap::new();
        rules.insert(
            "sprites/smoke.spr".into(),
            ConsistencyRule::ExactFile { md5: hash },
        );
        rules.insert(
            "models/p_ak47.mdl".into(),
            ConsistencyRule::ModelSpecifyBounds {
                mins: [-31.0, -8.0, -21.0],
                maxs: [31.0, 12.0, 31.0],
            },
        );
        let mut resources = vec![
            ResourceEntry {
                res_type: 2,
                filename: "sprites/smoke.spr".into(),
                index: 1,
                download_size: 100,
                flags: 0,
                md5: None,
                reserved: None,
            },
            ResourceEntry {
                res_type: 2,
                filename: "models/p_ak47.mdl".into(),
                index: 2,
                download_size: 200,
                flags: 0,
                md5: None,
                reserved: None,
            },
        ];
        let indices = attach_consistency_rules(&mut resources, &rules, 7);
        assert_eq!(indices, vec![0, 1]);

        let encode = |h: [u8; 16], mn: [f32; 3], mx: [f32; 3]| -> Vec<u8> {
            let mut w = MsgWriter::new();
            w.start_bit_writing();
            w.write_one_bit(true);
            w.write_bits(0, CONSISTENCY_RESPONSE_INDEX_BITS);
            w.write_bits(u32::from_le_bytes([h[0], h[1], h[2], h[3]]), 32);
            w.write_one_bit(true);
            w.write_bits(1, CONSISTENCY_RESPONSE_INDEX_BITS);
            for v in mn.into_iter().chain(mx) {
                w.write_bits(v.to_bits(), 32);
            }
            w.write_one_bit(false);
            w.end_bit_writing();
            let mut b = w.into_bytes();
            com_munge(&mut b, 7);
            b
        };

        let good = encode(hash, [-1.0, -1.0, -7.0], [1.0, 11.0, 28.0]);
        assert!(verify_consistency_response(&good, 7, &resources, &indices, &rules).is_ok());

        let bad_hash = encode([0x11; 16], [-1.0, -1.0, -7.0], [1.0, 11.0, 28.0]);
        assert!(verify_consistency_response(&bad_hash, 7, &resources, &indices, &rules).is_err());

        let bad_bounds = encode(hash, [-50.0, 0.0, 0.0], [1.0, 11.0, 28.0]);
        assert!(verify_consistency_response(&bad_bounds, 7, &resources, &indices, &rules).is_err());
    }

    struct MapFiles(BTreeMap<String, Vec<u8>>);

    impl ServerFileProvider for MapFiles {
        fn read_file(&self, rel_path: &str) -> Option<Vec<u8>> {
            self.0.get(&rel_path.to_ascii_lowercase()).cloned()
        }
    }

    struct EmptyGame;

    impl GameDll for EmptyGame {
        fn usermsgs(&self) -> cs_proto48::usermsg::UserMsgRegistry {
            cs_proto48::usermsg::UserMsgRegistry::cs16_default()
        }
        fn server_activate(&mut self, eng: &mut crate::EngineApi<'_>) {
            let _ = eng.precache_model("models/test.mdl");
        }
        fn server_deactivate(&mut self, _eng: &mut crate::EngineApi<'_>) {}
        fn spawn_entity(
            &mut self,
            _eng: &mut crate::EngineApi<'_>,
            _id: crate::EdictId,
            _classname: &str,
            _keys: &[(String, String)],
        ) -> bool {
            false
        }
        fn client_connect(
            &mut self,
            _eng: &mut crate::EngineApi<'_>,
            _slot: u8,
        ) -> Result<(), String> {
            Ok(())
        }
        fn client_put_in_server(&mut self, _eng: &mut crate::EngineApi<'_>, _slot: u8) {}
        fn client_disconnect(&mut self, _eng: &mut crate::EngineApi<'_>, _slot: u8) {}
        fn client_command(&mut self, _eng: &mut crate::EngineApi<'_>, _slot: u8, _argv: &[String]) {
        }
        fn client_userinfo_changed(&mut self, _eng: &mut crate::EngineApi<'_>, _slot: u8) {}
        fn run_usercmd(
            &mut self,
            _eng: &mut crate::EngineApi<'_>,
            _slot: u8,
            _cmd: &cs_proto48::delta::GoldSrcUserCmd,
            _random_seed: u32,
        ) {
        }
        fn start_frame(&mut self, _eng: &mut crate::EngineApi<'_>, _frametime: f32) {}
        fn update_client_data(
            &mut self,
            _eng: &mut crate::EngineApi<'_>,
            _slot: u8,
        ) -> cs_proto48::delta::GoldSrcClientData {
            Default::default()
        }
    }

    fn dummy_spray_wad() -> Vec<u8> {
        let (width, height) = (32u32, 32u32);
        let mip0 = (width * height) as usize;
        let mip1 = ((width / 2) * (height / 2)) as usize;
        let mip2 = ((width / 4) * (height / 4)) as usize;
        let mip3 = ((width / 8) * (height / 8)) as usize;
        let miptex_len = 40 + mip0 + mip1 + mip2 + mip3 + 2 + 256 * 3;
        let mut miptex = vec![0u8; miptex_len];
        miptex[0..6].copy_from_slice(b"{logo\0");
        miptex[16..20].copy_from_slice(&width.to_le_bytes());
        miptex[20..24].copy_from_slice(&height.to_le_bytes());
        let off0 = 40u32;
        let off1 = off0 + mip0 as u32;
        let off2 = off1 + mip1 as u32;
        let off3 = off2 + mip2 as u32;
        miptex[24..28].copy_from_slice(&off0.to_le_bytes());
        miptex[28..32].copy_from_slice(&off1.to_le_bytes());
        miptex[32..36].copy_from_slice(&off2.to_le_bytes());
        miptex[36..40].copy_from_slice(&off3.to_le_bytes());
        let pal_hdr = off3 as usize + mip3;
        miptex[pal_hdr..pal_hdr + 2].copy_from_slice(&256u16.to_le_bytes());
        let last_rgb = pal_hdr + 2 + 255 * 3;
        miptex[last_rgb..last_rgb + 3].copy_from_slice(&[0, 0, 255]);

        let dir_off = 12 + miptex.len();
        let mut wad = Vec::with_capacity(dir_off + 32);
        wad.extend_from_slice(b"WAD3");
        wad.extend_from_slice(&1u32.to_le_bytes());
        wad.extend_from_slice(&(dir_off as u32).to_le_bytes());
        wad.extend_from_slice(&miptex);
        let mut dir = [0u8; 32];
        dir[0..4].copy_from_slice(&12u32.to_le_bytes());
        dir[4..8].copy_from_slice(&(miptex.len() as u32).to_le_bytes());
        dir[8..12].copy_from_slice(&(miptex.len() as u32).to_le_bytes());
        dir[12] = 0x43;
        dir[16..22].copy_from_slice(b"{logo\0");
        wad.extend_from_slice(&dir);
        assert!(validate_spray_wad(&wad, MAX_CUSTOM_SPRAY_BYTES).is_ok());
        wad
    }

    fn dummy_server() -> Server<EmptyGame> {
        let mut files = BTreeMap::new();
        files.insert(
            "models/test.mdl".into(),
            vec![b'I', b'D', b'S', b'T', 1, 2, 3, 4],
        );
        let mut srv = Server::new(
            crate::ServerConfig::default(),
            crate::ServerMap::stub("de_dust2"),
            EmptyGame,
            cs_proto48::delta::DeltaRegistry::cs16_default(),
            cs_cvar::CVarRegistry::new_with_defaults(),
        );
        srv.set_file_provider(Box::new(MapFiles(files)));
        srv
    }

    fn connect_slot0(srv: &mut Server<EmptyGame>) {
        srv.clients[0] =
            crate::client::Client::connected(cs_transport::PeerAddr::Loopback(1), 1, 0.0);
        srv.views[0].in_use = true;
        srv.views[0].userinfo.set("name", "Player");
    }

    #[test]
    fn server_dlfile_serves_safe_files_and_rejects_missing_or_unsafe() {
        let mut srv = dummy_server();
        connect_slot0(&mut srv);
        srv.handle_dlfile(0, &["dlfile".into(), "models/test.mdl".into()]);
        assert!(
            srv.clients[0]
                .chan
                .is_file_transfer_active("models/test.mdl")
        );

        srv.handle_dlfile(0, &["dlfile".into(), "models/missing.mdl".into()]);
        assert!(srv.clients[0].chan.pending_reliable_bytes() > 0);
        srv.handle_dlfile(0, &["dlfile".into(), "../server.cfg".into()]);
    }

    #[test]
    fn a_name_of_a_spray_with_other_letters_stops_nobody() {
        let mut srv = dummy_server();
        connect_slot0(&mut srv);
        let names = [
            format!("!MD5a\u{e9}{}", "a".repeat(29)),
            format!("!MD5{}", "\u{20ac}".repeat(10) + "ab"),
            format!("!MD5{}", "+f".repeat(16)),
            "!MD5".to_string(),
            "!MD5\u{e9}".to_string(),
        ];
        for name in names {
            assert!(srv.customizations.get_by_md5_filename(&name).is_none());
            srv.handle_dlfile(0, &["dlfile".into(), name.clone()]);
            assert!(!srv.clients[0].chan.is_file_transfer_active(&name));
        }
    }

    #[test]
    fn a_file_that_is_too_big_is_not_even_read() {
        struct Big(std::sync::Arc<std::sync::atomic::AtomicUsize>);
        impl ServerFileProvider for Big {
            fn read_file(&self, _: &str) -> Option<Vec<u8>> {
                self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Some(vec![7; 3000])
            }
            fn file_size(&self, _: &str) -> Option<u32> {
                Some(3000)
            }
        }
        let read = std::sync::Arc::default();
        let mut srv = dummy_server();
        srv.set_file_provider(Box::new(Big(std::sync::Arc::clone(&read))));
        connect_slot0(&mut srv);
        srv.cvars.set("sv_filetransfermaxsize", "2999");
        srv.handle_dlfile(0, &["dlfile".into(), "models/big.mdl".into()]);
        assert_eq!(read.load(std::sync::atomic::Ordering::Relaxed), 0);
        srv.cvars.set("sv_filetransfermaxsize", "3000");
        srv.handle_dlfile(0, &["dlfile".into(), "models/big.mdl".into()]);
        assert_eq!(read.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert!(
            srv.clients[0]
                .chan
                .is_file_transfer_active("models/big.mdl")
        );
    }

    /// The file stream slot 0 is sent, as its client receives it.
    fn delivered_file(srv: &mut Server<EmptyGame>) -> Vec<u8> {
        use cs_proto48::netchan::{FRAGMENT_C2S_SIZE, NetChan};
        let mut client = NetChan::new(FRAGMENT_C2S_SIZE);
        for _ in 0..200 {
            let pkt = srv.clients[0].chan.build_packet(&[]);
            let file = client
                .process_packet(&pkt)
                .unwrap()
                .and_then(|inc| inc.completed_file_stream);
            if let Some(file) = file {
                return file;
            }
            let ack = client.build_packet(&[]);
            srv.clients[0].chan.process_packet(&ack).unwrap();
        }
        panic!("the file did not arrive");
    }

    #[test]
    fn files_go_out_packed_as_the_two_cvars_say() {
        // `Netchan_CreateFileFragments` (hw.dll `0x101db790`).
        let text = b"the same line again\n".repeat(500);
        let request = |compression: &str, max: &str| {
            let mut srv = dummy_server();
            let files = BTreeMap::from([("models/big.mdl".to_string(), text.clone())]);
            srv.set_file_provider(Box::new(MapFiles(files)));
            srv.cvars.set("sv_filetransfercompression", compression);
            srv.cvars.set("sv_filetransfermaxsize", max);
            connect_slot0(&mut srv);
            srv.handle_dlfile(0, &["dlfile".into(), "models/big.mdl".into()]);
            srv
        };
        let header = |word: &[u8]| {
            let mut h = b"models/big.mdl\0".to_vec();
            h.extend_from_slice(word);
            h.push(0);
            h.extend_from_slice(&(text.len() as u32).to_le_bytes());
            h
        };

        let mut srv = request("1", "10485760");
        let packed = delivered_file(&mut srv);
        let body = packed
            .strip_prefix(header(b"bz2").as_slice())
            .expect("packed");
        assert!(body.len() < text.len() / 10);
        let framed = [b"BZ2\0", body].concat();
        assert_eq!(decompress_stream(&framed, text.len()).unwrap(), text);
        // Asked for again, the kept body goes out.
        assert_eq!(
            srv.packed_files.get("models/big.mdl", &text).as_deref(),
            Some(body)
        );
        assert_eq!(srv.packed_files.held, body.len());

        let plain = delivered_file(&mut request("0", "10485760"));
        assert_eq!(plain, [header(b"uncompressed"), text.clone()].concat());

        // One byte over the limit is refused, the limit itself is not.
        for (max, sent) in [(text.len(), true), (text.len() - 1, false)] {
            let srv = request("1", &max.to_string());
            let chan = &srv.clients[0].chan;
            assert_eq!(chan.is_file_transfer_active("models/big.mdl"), sent);
        }
    }

    /// `len` bytes that do not pack.
    fn noise(len: usize) -> Vec<u8> {
        let mut x = 1u32;
        std::iter::repeat_with(|| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .take(len)
        .collect()
    }

    /// A net with one player at the other end.
    #[derive(Default)]
    struct Wire {
        to_server: std::collections::VecDeque<Vec<u8>>,
        sent: Vec<Vec<u8>>,
    }

    impl cs_transport::PacketTransport for Wire {
        fn send(
            &mut self,
            _to: cs_transport::PeerAddr,
            data: &[u8],
        ) -> Result<(), cs_transport::TransportError> {
            self.sent.push(data.to_vec());
            Ok(())
        }

        fn recv(&mut self) -> Option<(cs_transport::PeerAddr, Vec<u8>)> {
            let data = self.to_server.pop_front()?;
            Some((cs_transport::PeerAddr::Loopback(1), data))
        }
    }

    /// A server with `files`, and slot 0 at the point where a player asks for them.
    fn server_of(files: &[(&str, &[u8])]) -> Server<EmptyGame> {
        let mut srv = dummy_server();
        let files = files
            .iter()
            .map(|(name, bytes)| (name.to_string(), bytes.to_vec()))
            .collect();
        srv.set_file_provider(Box::new(MapFiles(files)));
        connect_slot0(&mut srv);
        srv.clients[0].state = ClientState::Signon(SignonStage::AwaitSpawn);
        srv
    }

    fn ask(srv: &mut Server<EmptyGame>, path: &str) {
        srv.handle_stringcmd(0, &format!("dlfile {path}"), &mut false);
    }

    /// Runs the server for `secs`; the player answers every `every` seconds, and takes in what
    /// it is sent when it `acknowledges`. Returns the files that arrived.
    fn run(
        srv: &mut Server<EmptyGame>,
        wire: &mut Wire,
        player: &mut cs_proto48::netchan::NetChan,
        acknowledges: bool,
        secs: f64,
        every: f64,
    ) -> Vec<Vec<u8>> {
        let mut files = Vec::new();
        let end = srv.real_time + secs;
        while srv.real_time < end && !srv.clients[0].is_free() {
            for packet in std::mem::take(&mut wire.sent) {
                if acknowledges && let Ok(Some(incoming)) = player.process_packet(&packet) {
                    files.extend(incoming.completed_file_stream);
                }
            }
            wire.to_server.push_back(player.build_packet(&[]));
            let now = srv.real_time + every;
            srv.frame(wire, now);
        }
        files
    }

    #[test]
    fn a_player_gets_every_file_of_a_map_longer_than_the_limit_for_messages() {
        use cs_proto48::netchan::{FRAGMENT_C2S_SIZE, NetChan};
        let (map, wad) = (noise(700_000), noise(300_000));
        let mut srv = server_of(&[
            ("maps/a.bsp", &map),
            ("a.wad", &wad),
            ("sound/a.wav", b"RIFF"),
        ]);
        let mut player = NetChan::new(FRAGMENT_C2S_SIZE);
        player.set_max_incoming_stream(1 << 20);
        let asked = [
            "maps/a.bsp",
            "gone.wad",
            "sound/a.wav",
            "a.wad",
            "sound/a.wav",
        ];
        for path in asked {
            ask(&mut srv, path);
        }
        // One file is held for the player, however many were asked for.
        assert!(srv.clients[0].chan.pending_reliable_bytes() < map.len() + 1000);
        assert_eq!(srv.clients[0].asked_files.len(), 4);

        let mut wire = Wire::default();
        let files = run(&mut srv, &mut wire, &mut player, true, 60.0, 0.05);
        assert!(!srv.clients[0].is_free());
        let lengths: Vec<_> = files.iter().map(Vec::len).collect();
        assert_eq!(files.len(), 4, "{lengths:?}");
        assert!(files[0].starts_with(b"maps/a.bsp\0") && files[0].ends_with(&map));
        assert!(files[1].ends_with(b"RIFF"));
        assert!(files[2].starts_with(b"a.wad\0") && files[2].ends_with(&wad));
        // The game's client strikes one of two equal names off its list for each file it gets.
        assert_eq!(files[3], files[1]);
    }

    #[test]
    fn a_download_may_take_long_but_must_go_on() {
        use cs_proto48::netchan::{FRAGMENT_C2S_SIZE, NetChan};
        let map = noise(200_000);
        // A piece a second takes longer than a sign-on may, and nobody is dropped.
        let mut srv = server_of(&[("maps/a.bsp", &map)]);
        let limit = srv.cfg.signon_timeout_secs;
        ask(&mut srv, "maps/a.bsp");
        let mut wire = Wire::default();
        let mut player = NetChan::new(FRAGMENT_C2S_SIZE);
        let files = run(&mut srv, &mut wire, &mut player, true, 1.5 * limit, 1.0);
        assert!(files.is_empty() && !srv.clients[0].is_free());
        let files = run(&mut srv, &mut wire, &mut player, true, 30.0, 1.0);
        assert!(files.len() == 1 && !srv.clients[0].is_free());
        // With the files here the time runs again.
        run(&mut srv, &mut wire, &mut player, true, limit + 5.0, 1.0);
        assert!(srv.clients[0].is_free());

        // One who asks and never acknowledges is heard all the time, and dropped, with a word.
        let mut srv = server_of(&[("maps/a.bsp", &map)]);
        ask(&mut srv, "maps/a.bsp");
        let mut wire = Wire::default();
        let mut player = NetChan::new(FRAGMENT_C2S_SIZE);
        run(&mut srv, &mut wire, &mut player, false, limit - 5.0, 1.0);
        assert!(!srv.clients[0].is_free());
        run(&mut srv, &mut wire, &mut player, false, 10.0, 1.0);
        assert!(srv.clients[0].is_free());
        let last = wire.sent.last().expect("a farewell");
        let mut reader = NetChan::new(FRAGMENT_C2S_SIZE);
        let farewell = reader.process_packet(last).unwrap().unwrap().payload;
        assert!(farewell.windows(9).any(|w| w == b"Timed out"));
    }

    /// The server sees nothing of what a player fetches from the web server of `sv_downloadurl`.
    #[test]
    fn a_player_who_fetches_from_the_web_may_take_long() {
        use cs_proto48::netchan::{FRAGMENT_C2S_SIZE, NetChan};
        for (url, stays) in [("http://files.test/cstrike", true), ("", false)] {
            let mut srv = server_of(&[]);
            srv.cvars.set("sv_downloadurl", url);
            let secs = 3.0 * srv.cfg.signon_timeout_secs;
            let mut player = NetChan::new(FRAGMENT_C2S_SIZE);
            run(&mut srv, &mut Wire::default(), &mut player, true, secs, 1.0);
            assert_eq!(!srv.clients[0].is_free(), stays, "{url}");
        }
    }

    #[test]
    fn the_files_a_player_may_ask_for_have_an_end() {
        // All the files of a large map in one go, far more than other commands may be sent.
        let mut srv = server_of(&[("maps/a.bsp", &noise(5000))]);
        ask(&mut srv, "maps/a.bsp");
        for i in 0..1500 {
            ask(&mut srv, &format!("sound/kz/{i}.wav"));
        }
        assert_eq!(srv.clients[0].asked_files.len(), 1500);
        for i in 1500..4000 {
            ask(&mut srv, &format!("sound/kz/{i}.wav"));
        }
        assert!(srv.clients[0].asked_files.len() < MAX_ASKED_FILES);
        // A new map starts afresh.
        srv.clients[0].restart_signon(0.0);
        assert!(srv.clients[0].asked_files.is_empty());
        assert_eq!(srv.clients[0].files_promised, 0);
    }

    #[test]
    fn server_mp_consistency_accepts_match_and_kicks_mismatch() {
        let mut srv = dummy_server();
        let model_bytes = vec![b'I', b'D', b'S', b'T', 1, 2, 3, 4];
        let hash = md5_digest(&model_bytes);
        srv.set_consistency_rule("models/test.mdl", ConsistencyRule::ExactFile { md5: hash });
        connect_slot0(&mut srv);
        srv.on_stage_sendres(0);
        assert_eq!(srv.clients[0].expected_consistency.len(), 1);
        let idx = srv.clients[0].expected_consistency[0];
        let spawn_count = srv.spawn_count() as i32;

        let build_reply = |h: [u8; 16]| {
            let mut w = MsgWriter::new();
            w.start_bit_writing();
            w.write_one_bit(true);
            w.write_bits(u32::from(idx), CONSISTENCY_RESPONSE_INDEX_BITS);
            w.write_bits(u32::from_le_bytes([h[0], h[1], h[2], h[3]]), 32);
            w.write_one_bit(false);
            w.end_bit_writing();
            let mut b = w.into_bytes();
            com_munge(&mut b, spawn_count);
            b
        };

        srv.handle_file_consistency(0, &build_reply(hash));
        assert!(srv.clients[0].consistency_verified);
        assert!(srv.stage_spawn_check_consistency(0));

        // Mismatch kicks client.
        srv.clients[0].consistency_verified = false;
        srv.handle_file_consistency(0, &build_reply([0xFF; 16]));
        assert!(srv.clients[0].is_free());
    }

    /// `SV_SendConsistencyList` (hw.dll `0x1021e2d0`, swds.dll `0x1021cb10`) leaves at once while
    /// `maxplayers` is 1.
    #[test]
    fn a_one_player_server_asks_for_no_files() {
        for (max_clients, asked) in [(1, 0), (2, 1)] {
            let mut srv = dummy_server();
            srv.cfg.max_clients = max_clients;
            srv.set_consistency_rule(
                "models/test.mdl",
                ConsistencyRule::ExactFile { md5: [7; 16] },
            );
            connect_slot0(&mut srv);
            srv.on_stage_sendres(0);
            assert_eq!(srv.clients[0].expected_consistency.len(), asked);
            assert_eq!(srv.stage_spawn_check_consistency(0), asked == 0);
        }
    }

    #[test]
    fn only_the_first_sv_uploadmaxcount_files_of_a_player_count() {
        let entry = |flags| ResourceEntry {
            res_type: crate::precache::res_type::DECAL,
            filename: "!MD5".into(),
            index: 0,
            download_size: 100,
            flags,
            md5: Some([flags; 16]),
            reserved: None,
        };
        // Two models or sounds, then the spray.
        let files = [entry(0), entry(0), entry(4)];
        for (most, asked) in [("10", true), ("3", true), ("2", false), ("0", true)] {
            let mut srv = dummy_server();
            connect_slot0(&mut srv);
            srv.console_command(&format!("sv_uploadmaxcount {most}"));
            srv.handle_clc_resourcelist(0, &files);
            assert_eq!(
                srv.clients[0].expected_spray_md5.is_some(),
                asked,
                "sv_uploadmaxcount {most}"
            );
        }
    }

    #[test]
    fn server_caches_uploaded_custom_spray_and_broadcasts_customization() {
        let mut srv = dummy_server();
        connect_slot0(&mut srv);
        srv.clients[0].state = ClientState::Active;
        let wad = dummy_spray_wad();
        let md5 = md5_digest(&wad);
        let name = format!("!MD5{}", md5_digest_hex(&md5));
        srv.handle_clc_resourcelist(
            0,
            &[ResourceEntry {
                res_type: crate::precache::res_type::DECAL,
                filename: name.clone(),
                index: 0,
                download_size: wad.len() as u32,
                flags: 4,
                md5: Some(md5),
                reserved: None,
            }],
        );
        assert_eq!(srv.clients[0].expected_spray_md5, Some(md5));

        let mut stream = Vec::new();
        stream.extend_from_slice(name.as_bytes());
        stream.push(0);
        stream.push(0); // empty compressor
        stream.extend_from_slice(&(wad.len() as u32).to_le_bytes());
        stream.extend_from_slice(&wad);
        srv.handle_incoming_file_stream(0, &stream);
        assert!(srv.customization_store().contains_md5(&md5));
        assert_eq!(
            srv.customization_store().get_by_md5_filename(&name),
            Some(wad.as_slice())
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn gap_011_upload_persists_custom_hpk_and_enforces_hpk_maxsize() {
        let unique = format!(
            "cs16_gap011_upload_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let hpk_path = dir.join("custom.hpk");

        let make_stream = |wad: &[u8]| -> (String, [u8; 16], Vec<u8>) {
            let md5 = md5_digest(wad);
            let name = format!("!MD5{}", md5_digest_hex(&md5));
            let mut stream = Vec::new();
            stream.extend_from_slice(name.as_bytes());
            stream.push(0);
            stream.push(0);
            stream.extend_from_slice(&(wad.len() as u32).to_le_bytes());
            stream.extend_from_slice(wad);
            (name, md5, stream)
        };

        let mut wad1 = dummy_spray_wad();
        wad1[12 + 40] = 0x11;
        let mut wad2 = dummy_spray_wad();
        wad2[12 + 40] = 0x22;
        let (_, md5_1, stream1) = make_stream(&wad1);
        let (_, md5_2, stream2) = make_stream(&wad2);

        // 1) Negative hpk_maxsize clamps to "0" (unlimited) and upload persists custom.hpk on disk.
        let mut srv = dummy_server();
        connect_slot0(&mut srv);
        srv.clients[0].state = ClientState::Active;
        srv.set_cvar("hpk_maxsize", "-3");
        assert_eq!(srv.set_custom_hpk_path(hpk_path.clone()).unwrap(), 0);
        assert_eq!(srv.cvar_str("hpk_maxsize"), "0");

        srv.clients[0].expected_spray_md5 = Some(md5_1);
        srv.handle_incoming_file_stream(0, &stream1);
        assert!(hpk_path.exists(), "upload must persist custom.hpk to disk");
        let on_disk_1 = std::fs::read(&hpk_path).unwrap();
        assert_eq!(HpakArchive::parse(&on_disk_1).unwrap().lumps.len(), 1);

        // 2) Setting decimal hpk_maxsize just below 2-lump size (swds.dll:0x101c79a0 1e6 multiplier)
        //    causes HPAK_CheckSize to delete custom.hpk and clear the persistent store.
        let two_lump_min = on_disk_1.len();
        let cap_mb = (two_lump_min as f64) / 1_000_000.0;
        srv.set_cvar("hpk_maxsize", &format!("{cap_mb:.6}"));
        srv.clients[0].expected_spray_md5 = Some(md5_2);
        srv.handle_incoming_file_stream(0, &stream2);
        assert!(
            !hpk_path.exists(),
            "HPAK_CheckSize must delete custom.hpk once file size >= hpk_maxsize * 1_000_000"
        );
        assert_eq!(srv.customization_store().spray_count(), 0);

        // 3) Startup HPAK_CheckSize deletes an oversized custom.hpk before loading.
        srv.set_cvar("hpk_maxsize", "0");
        srv.clients[0].expected_spray_md5 = Some(md5_1);
        srv.handle_incoming_file_stream(0, &stream1);
        assert!(hpk_path.exists());

        let mut srv2 = dummy_server();
        srv2.set_cvar("hpk_maxsize", "0.0001"); // 100 bytes (< 1 spray WAD)
        assert_eq!(srv2.set_custom_hpk_path(hpk_path.clone()).unwrap(), 0);
        assert!(
            !hpk_path.exists(),
            "set_custom_hpk_path must delete oversized custom.hpk at startup"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
