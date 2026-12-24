//! `cellarray.inc`, `celltrie.inc`, `cellstack.inc` and `datapack.inc`.

use std::collections::{BTreeMap, BTreeSet};

use crate::natives::AmxxHostState;
use crate::table::StateFn;
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

fn fail<T>(text: String) -> Result<T, AmxError> {
    Err(AmxError::Native(text))
}

/// Handle table that gives freed numbers out again, lowest first, like the original.
#[derive(Debug)]
pub(crate) struct Handles<T> {
    what: &'static str,
    slots: Vec<Option<T>>,
    /// The plugin that made the entry of the slot.
    owners: Vec<usize>,
    /// The empty slots.
    free: BTreeSet<usize>,
}

impl<T> Handles<T> {
    pub(crate) const fn new(what: &'static str) -> Self {
        Self {
            what,
            slots: Vec::new(),
            owners: Vec::new(),
            free: BTreeSet::new(),
        }
    }

    pub(crate) fn add(&mut self, value: T) -> i32 {
        self.add_for(0, value)
    }

    fn add_for(&mut self, owner: usize, value: T) -> i32 {
        let i = self.free.pop_first().unwrap_or_else(|| {
            self.slots.push(None);
            self.owners.push(owner);
            self.slots.len() - 1
        });
        self.slots[i] = Some(value);
        self.owners[i] = owner;
        i as i32 + 1
    }

    fn slot(&mut self, handle: i32) -> Option<&mut Option<T>> {
        self.slots
            .get_mut(usize::try_from(handle).ok()?.checked_sub(1)?)
    }

    pub(crate) fn get(&mut self, handle: i32) -> Result<&mut T, AmxError> {
        let what = self.what;
        match self.slot(handle).and_then(Option::as_mut) {
            Some(v) => Ok(v),
            None => fail(format!("Invalid {what} handle provided ({handle})")),
        }
    }

    fn view(&self, handle: i32) -> Option<&T> {
        self.slots
            .get(usize::try_from(handle).ok()?.checked_sub(1)?)?
            .as_ref()
    }

    fn owner(&self, handle: i32) -> usize {
        let i = usize::try_from(handle).ok().and_then(|h| h.checked_sub(1));
        i.and_then(|i| self.owners.get(i)).copied().unwrap_or(0)
    }

    fn count_of(&self, owner: usize) -> usize {
        self.owned_by(owner).count()
    }

    fn owned_by(&self, owner: usize) -> impl Iterator<Item = &T> {
        let all = self.slots.iter().zip(&self.owners);
        all.filter_map(move |(v, &o)| v.as_ref().filter(|_| o == owner))
    }

    pub(crate) fn remove(&mut self, handle: i32) -> Option<T> {
        let gone = self.slot(handle)?.take()?;
        self.free.insert(handle as usize - 1);
        Some(gone)
    }

    /// `Destroy...(&handle)`: frees the entry and sets the plugin's variable to 0.
    pub(crate) fn destroy(&mut self, vm: &mut PawnVm, p: i32) -> Res {
        let addr = vm.param(p, 1)?;
        if self.remove(vm.read_cell(addr)?).is_none() {
            return Ok(0);
        }
        vm.write_cell(addr, 0)?;
        Ok(1)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CellArray {
    pub cellsize: usize,
    pub rows: Vec<Vec<i32>>,
}

/// The most memory the arrays, maps, stacks and data packs of one plugin may take together. The
/// original has no limit but the 2 GB of its process.
const MAX_PLUGIN_BYTES: usize = 64 << 20;

/// What a container, a row, a key or a pack item takes besides its data: its own `Vec` and the
/// block it is in.
const ENTRY_BYTES: usize = 48;

fn row_bytes(cells: usize) -> usize {
    cells.saturating_mul(4).saturating_add(ENTRY_BYTES)
}

fn rows_bytes(rows: &[Vec<i32>]) -> usize {
    rows.iter().map(|r| row_bytes(r.len())).sum()
}

impl CellArray {
    fn string_row(&self, s: &[u8]) -> Vec<i32> {
        let mut row = vec![0; self.cellsize];
        for (cell, &b) in row.iter_mut().zip(s.iter().take(self.cellsize - 1)) {
            *cell = i32::from(b);
        }
        row
    }

    fn row(&mut self, item: i32) -> Result<&mut Vec<i32>, AmxError> {
        let count = self.rows.len();
        match usize::try_from(item)
            .ok()
            .and_then(|i| self.rows.get_mut(i))
        {
            Some(r) => Ok(r),
            None => fail(format!("Invalid index {item} (count: {count})")),
        }
    }
}

/// The bytes of a string kept one character per cell.
pub(crate) fn row_string(row: &[i32]) -> Vec<u8> {
    row.iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect()
}

#[derive(Debug, Clone)]
pub(crate) enum TrieValue {
    Cell(i32),
    Str(Vec<u8>),
    Array(Vec<i32>),
}

impl TrieValue {
    /// The memory of an entry with this value.
    fn bytes(&self, key: &[u8]) -> usize {
        let data = match self {
            Self::Cell(_) => 0,
            Self::Str(s) => s.len(),
            Self::Array(a) => a.len() * 4,
        };
        2 * ENTRY_BYTES + key.len() + data
    }
}

type Trie = BTreeMap<Vec<u8>, TrieValue>;

#[derive(Debug)]
struct TrieIter {
    entries: Vec<(Vec<u8>, TrieValue)>,
    pos: usize,
}

#[derive(Debug)]
struct Stack {
    blocksize: usize,
    rows: Vec<Vec<i32>>,
}

#[derive(Debug, Clone)]
enum PackItem {
    Cell(i32),
    Float(i32),
    Str(Vec<u8>),
}

#[derive(Debug, Default)]
struct DataPack {
    items: Vec<PackItem>,
    pos: usize,
}

impl PackItem {
    fn bytes(&self) -> usize {
        match self {
            Self::Str(s) => ENTRY_BYTES + s.len(),
            _ => ENTRY_BYTES,
        }
    }
}

impl DataPack {
    fn write(&mut self, item: PackItem) {
        self.items.truncate(self.pos);
        self.items.push(item);
        self.pos += 1;
    }

    fn read(&mut self) -> Result<PackItem, AmxError> {
        match self.items.get(self.pos) {
            Some(i) => {
                self.pos += 1;
                Ok(i.clone())
            }
            None => fail("DataPack operation is out of bounds.".into()),
        }
    }
}

/// Everything the container natives keep between calls.
#[derive(Debug)]
pub(crate) struct ContainerStore {
    pub(crate) arrays: Handles<CellArray>,
    tries: Handles<Trie>,
    snapshots: Handles<Vec<Vec<u8>>>,
    iters: Handles<TrieIter>,
    stacks: Handles<Stack>,
    packs: Handles<DataPack>,
    /// Rows `ArrayGetStringHandle` was called for, for `%a`; the oldest are overwritten.
    string_handles: Vec<(i32, i32)>,
    next_string_handle: usize,
    /// The plugin whose native runs.
    pub(crate) caller: usize,
    /// The most each plugin can have in use: what was counted and all that was added since.
    in_use: Vec<usize>,
}

const MAX_STRING_HANDLES: usize = 256;

impl ContainerStore {
    pub(crate) fn new() -> Self {
        Self {
            arrays: Handles::new("array"),
            tries: Handles::new("map"),
            snapshots: Handles::new("trie snapshot"),
            iters: Handles::new("map iterator"),
            stacks: Handles::new("stack"),
            packs: Handles::new("datapack"),
            string_handles: Vec::new(),
            next_string_handle: 0,
            caller: 0,
            in_use: Vec::new(),
        }
    }

    fn count(&self, owner: usize) -> usize {
        let arrays = self.arrays.owned_by(owner).map(|a| rows_bytes(&a.rows));
        let stacks = self.stacks.owned_by(owner).map(|s| rows_bytes(&s.rows));
        let tries = self
            .tries
            .owned_by(owner)
            .flatten()
            .map(|(k, v)| v.bytes(k));
        let snaps = self.snapshots.owned_by(owner).flatten();
        let iters = self.iters.owned_by(owner).flat_map(|i| &i.entries);
        let packs = self.packs.owned_by(owner).flat_map(|p| &p.items);
        let containers = self.arrays.count_of(owner)
            + self.tries.count_of(owner)
            + self.snapshots.count_of(owner)
            + self.iters.count_of(owner)
            + self.stacks.count_of(owner)
            + self.packs.count_of(owner);
        arrays.sum::<usize>()
            + stacks.sum::<usize>()
            + tries.sum::<usize>()
            + snaps.map(|k| ENTRY_BYTES + k.len()).sum::<usize>()
            + iters.map(|(k, v)| v.bytes(k)).sum::<usize>()
            + packs.map(PackItem::bytes).sum::<usize>()
            + containers * ENTRY_BYTES
    }

    /// Whether `owner` may take `bytes` more. What it gave back is only noticed by counting, and
    /// it is counted only when the sum of all it ever took reaches the limit.
    fn grow(&mut self, owner: usize, bytes: usize) -> Result<(), AmxError> {
        if self.in_use.len() <= owner {
            self.in_use.resize(owner + 1, 0);
        }
        let mut sum = self.in_use[owner].saturating_add(bytes);
        if sum > MAX_PLUGIN_BYTES {
            self.in_use[owner] = self.count(owner);
            sum = self.in_use[owner].saturating_add(bytes);
        }
        if sum > MAX_PLUGIN_BYTES {
            return fail(format!(
                "Out of memory: the arrays of a plugin may take {} MB together",
                MAX_PLUGIN_BYTES >> 20
            ));
        }
        self.in_use[owner] = sum;
        Ok(())
    }

    /// Room for a new container of the calling plugin with rows of `cells` and `bytes` of
    /// contents; gives the plugin.
    fn admit(&mut self, cells: usize, bytes: usize) -> Result<usize, AmxError> {
        let owner = self.caller;
        if row_bytes(cells) > MAX_PLUGIN_BYTES {
            return self.grow(owner, row_bytes(cells)).map(|()| owner);
        }
        self.grow(owner, bytes.saturating_add(ENTRY_BYTES))?;
        Ok(owner)
    }

    fn grow_array(&mut self, handle: i32, rows: usize) -> Result<(), AmxError> {
        let row = row_bytes(self.arrays.get(handle)?.cellsize);
        self.grow(self.arrays.owner(handle), row.saturating_mul(rows))
    }

    pub(crate) fn handle_string(&self, handle: i32) -> Option<Vec<u8>> {
        let i = usize::try_from(handle).ok()?.checked_sub(1)?;
        let (array, item) = *self.string_handles.get(i)?;
        let rows = &self.arrays.view(array)?.rows;
        rows.get(usize::try_from(item).ok()?).map(|r| row_string(r))
    }
}

/// `count` cells at `addr`.
pub(crate) fn read_cells(vm: &PawnVm, addr: i32, count: usize) -> Result<Vec<i32>, AmxError> {
    (0..count as i32)
        .map(|i| vm.read_cell(addr.wrapping_add(i * 4)))
        .collect()
}

pub(crate) fn write_cells(vm: &mut PawnVm, addr: i32, cells: &[i32]) -> Result<(), AmxError> {
    for (i, &v) in cells.iter().enumerate() {
        vm.write_cell(addr.wrapping_add(i as i32 * 4), v)?;
    }
    Ok(())
}

/// Writes an optional `&out` argument.
fn write_ref(vm: &mut PawnVm, p: i32, index: usize, value: i32) -> Result<(), AmxError> {
    if vm.param_count(p)? >= index {
        let a = vm.param(p, index)?;
        vm.write_cell(a, value)?;
    }
    Ok(())
}

fn put_bytes(vm: &mut PawnVm, p: i32, out: usize, s: &[u8]) -> Res {
    let addr = vm.param(p, out)?;
    let max = vm.param(p, out + 1)?.max(0) as usize;
    Ok(vm.set_bytes(addr, s, max)? as i32)
}

/// Copies at most the cells of argument `out + 1` to argument `out`.
fn put_cells(vm: &mut PawnVm, p: i32, out: usize, cells: &[i32]) -> Res {
    let addr = vm.param(p, out)?;
    let n = cells.len().min(vm.param(p, out + 1)?.max(0) as usize);
    write_cells(vm, addr, &cells[..n])?;
    Ok(n as i32)
}

/// The row an `...Array` native stores: `size` cells of the argument, -1 for a whole row.
fn input_row(
    vm: &PawnVm,
    p: i32,
    index: usize,
    cellsize: usize,
    size: i32,
) -> Result<Vec<i32>, AmxError> {
    let n = usize::try_from(size).map_or(cellsize, |s| s.min(cellsize));
    let mut row = read_cells(vm, vm.param(p, index)?, n)?;
    row.resize(cellsize, 0);
    Ok(row)
}

/// Which kind of value an array native works on.
#[derive(Clone, Copy)]
enum Kind {
    Cell,
    Str,
    Array,
}

/// The new row from argument `index`.
fn new_row(
    vm: &PawnVm,
    p: i32,
    index: usize,
    a: &CellArray,
    kind: Kind,
) -> Result<Vec<i32>, AmxError> {
    Ok(match kind {
        Kind::Cell => {
            let mut row = vec![0; a.cellsize];
            row[0] = vm.param(p, index)?;
            row
        }
        Kind::Str => a.string_row(&vm.param_bytes(p, index)?),
        Kind::Array => input_row(vm, p, index, a.cellsize, vm.param_or(p, index + 1, -1)?)?,
    })
}

fn array<'s>(s: &'s mut AmxxHostState, vm: &PawnVm, p: i32) -> Result<&'s mut CellArray, AmxError> {
    s.containers.arrays.get(vm.param(p, 1)?)
}

fn array_push(s: &mut AmxxHostState, vm: &PawnVm, p: i32, kind: Kind) -> Res {
    s.containers.grow_array(vm.param(p, 1)?, 1)?;
    let a = array(s, vm, p)?;
    let row = new_row(vm, p, 2, a, kind)?;
    a.rows.push(row);
    Ok(a.rows.len() as i32 - 1)
}

fn array_insert(s: &mut AmxxHostState, vm: &PawnVm, p: i32, kind: Kind, after: usize) -> Res {
    let item = vm.param(p, 2)?;
    array(s, vm, p)?.row(item)?;
    s.containers.grow_array(vm.param(p, 1)?, 1)?;
    let a = array(s, vm, p)?;
    let row = match kind {
        // These have no size argument.
        Kind::Array => input_row(vm, p, 3, a.cellsize, -1)?,
        _ => new_row(vm, p, 3, a, kind)?,
    };
    a.rows.insert(item as usize + after, row);
    Ok(1)
}

/// The cell and the byte in it that `block` with `asChar` means.
fn block_of(row_len: usize, block: i32, as_char: bool) -> Result<(usize, u32), AmxError> {
    let b = usize::try_from(block).unwrap_or(usize::MAX);
    let (cell, byte) = if as_char {
        (b / 4, (b % 4) as u32)
    } else {
        (b, 0)
    };
    if cell >= row_len {
        return fail(format!("Invalid block {block} (blocksize: {row_len})"));
    }
    Ok((cell, byte * 8))
}

fn block_get(row: &[i32], block: i32, as_char: bool) -> Res {
    let (cell, shift) = block_of(row.len(), block, as_char)?;
    Ok(if as_char {
        i32::from((row[cell] >> shift) as i8)
    } else {
        row[cell]
    })
}

/// An existing key with the `replace` argument off is left alone.
fn trie_set(s: &mut AmxxHostState, vm: &PawnVm, p: i32, value: TrieValue, replace: usize) -> Res {
    let t = s.containers.tries.get(vm.param(p, 1)?)?;
    let key = vm.param_bytes(p, 2)?;
    if vm.param_or(p, replace, 1)? == 0 && t.contains_key(&key) {
        return Ok(0);
    }
    let owner = s.containers.tries.owner(vm.param(p, 1)?);
    s.containers.grow(owner, value.bytes(&key))?;
    s.containers.tries.get(vm.param(p, 1)?)?.insert(key, value);
    Ok(1)
}

/// Writes a value of the wanted kind to argument `out`; 0 when the entry holds another kind.
fn put_value(vm: &mut PawnVm, p: i32, out: usize, value: Option<&TrieValue>, kind: Kind) -> Res {
    match (value, kind) {
        (Some(&TrieValue::Cell(v)), Kind::Cell) => {
            let a = vm.param(p, out)?;
            vm.write_cell(a, v)?;
        }
        (Some(TrieValue::Str(v)), Kind::Str) => {
            let n = put_bytes(vm, p, out, v)?;
            write_ref(vm, p, out + 2, n)?;
        }
        (Some(TrieValue::Array(v)), Kind::Array) => {
            let n = put_cells(vm, p, out, v)?;
            write_ref(vm, p, out + 2, n)?;
        }
        _ => return Ok(0),
    }
    Ok(1)
}

fn trie_get(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32, kind: Kind) -> Res {
    let t = s.containers.tries.get(vm.param(p, 1)?)?;
    let key = vm.param_bytes(p, 2)?;
    put_value(vm, p, 3, t.get(&key), kind)
}

fn trie_iter_get(s: &mut AmxxHostState, vm: &mut PawnVm, p: i32, kind: Kind) -> Res {
    let it = s.containers.iters.get(vm.param(p, 1)?)?;
    put_value(vm, p, 2, it.entries.get(it.pos).map(|(_, v)| v), kind)
}

fn stack_push(s: &mut AmxxHostState, vm: &PawnVm, p: i32, kind: Kind) -> Res {
    let handle = vm.param(p, 1)?;
    let shape = CellArray {
        cellsize: s.containers.stacks.get(handle)?.blocksize,
        rows: Vec::new(),
    };
    let owner = s.containers.stacks.owner(handle);
    s.containers.grow(owner, row_bytes(shape.cellsize))?;
    let row = new_row(vm, p, 2, &shape, kind)?;
    s.containers.stacks.get(handle)?.rows.push(row);
    Ok(1)
}

fn pack<'s>(s: &'s mut AmxxHostState, vm: &PawnVm, p: i32) -> Result<&'s mut DataPack, AmxError> {
    s.containers.packs.get(vm.param(p, 1)?)
}

fn pack_write(s: &mut AmxxHostState, vm: &PawnVm, p: i32, item: PackItem) -> Result<(), AmxError> {
    pack(s, vm, p)?;
    let owner = s.containers.packs.owner(vm.param(p, 1)?);
    s.containers.grow(owner, item.bytes())?;
    pack(s, vm, p)?.write(item);
    Ok(())
}

fn snapshot_key<'s>(s: &'s mut AmxxHostState, vm: &PawnVm, p: i32) -> Result<&'s [u8], AmxError> {
    let snap = s.containers.snapshots.get(vm.param(p, 1)?)?;
    let i = vm.param(p, 2)?;
    match usize::try_from(i).ok().and_then(|i| snap.get(i)) {
        Some(k) => Ok(k),
        None => fail(format!("Invalid index {i} (count: {})", snap.len())),
    }
}

fn pack_mismatch<T>() -> Result<T, AmxError> {
    fail("DataPack operation is invalid.".into())
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    // cellarray.inc
    ("ArrayCreate", |s, vm, p| {
        let size = vm.param_or(p, 1, 1)?;
        if size <= 0 {
            return fail(format!("Invalid array size ({size})"));
        }
        let owner = s.containers.admit(size as usize, 0)?;
        let array = CellArray {
            cellsize: size as usize,
            rows: Vec::new(),
        };
        Ok(s.containers.arrays.add_for(owner, array))
    }),
    ("ArrayClone", |s, vm, p| {
        let bytes = rows_bytes(&array(s, vm, p)?.rows);
        let owner = s.containers.admit(0, bytes)?;
        let copy = array(s, vm, p)?.clone();
        Ok(s.containers.arrays.add_for(owner, copy))
    }),
    ("ArrayDestroy", |s, vm, p| {
        s.containers.arrays.destroy(vm, p)
    }),
    ("ArrayClear", |s, vm, p| {
        array(s, vm, p)?.rows.clear();
        Ok(1)
    }),
    ("ArraySize", |s, vm, p| {
        Ok(array(s, vm, p)?.rows.len() as i32)
    }),
    ("ArrayResize", |s, vm, p| {
        let a = array(s, vm, p)?;
        let n = vm.param(p, 2)?;
        if n < 0 {
            return fail(format!("Unable to resize array to \"{n}\""));
        }
        let more = (n as usize).saturating_sub(a.rows.len());
        s.containers.grow_array(vm.param(p, 1)?, more)?;
        let a = array(s, vm, p)?;
        let row = vec![0; a.cellsize];
        a.rows.resize(n as usize, row);
        Ok(1)
    }),
    ("ArrayPushCell", |s, vm, p| array_push(s, vm, p, Kind::Cell)),
    ("ArrayPushString", |s, vm, p| {
        array_push(s, vm, p, Kind::Str)
    }),
    ("ArrayPushArray", |s, vm, p| {
        array_push(s, vm, p, Kind::Array)
    }),
    ("ArrayGetCell", |s, vm, p| {
        let row = array(s, vm, p)?.row(vm.param(p, 2)?)?;
        block_get(row, vm.param_or(p, 3, 0)?, vm.param_or(p, 4, 0)? != 0)
    }),
    ("ArrayGetString", |s, vm, p| {
        let text = row_string(array(s, vm, p)?.row(vm.param(p, 2)?)?);
        put_bytes(vm, p, 3, &text)
    }),
    ("ArrayGetArray", |s, vm, p| {
        let row = array(s, vm, p)?.row(vm.param(p, 2)?)?;
        let n = usize::try_from(vm.param_or(p, 4, -1)?).map_or(row.len(), |n| n.min(row.len()));
        let out = vm.param(p, 3)?;
        write_cells(vm, out, &row[..n])?;
        Ok(n as i32)
    }),
    ("ArraySetCell", |s, vm, p| {
        let row = array(s, vm, p)?.row(vm.param(p, 2)?)?;
        let value = vm.param(p, 3)?;
        let as_char = vm.param_or(p, 5, 0)? != 0;
        let (cell, shift) = block_of(row.len(), vm.param_or(p, 4, 0)?, as_char)?;
        row[cell] = if as_char {
            (row[cell] & !(0xFF << shift)) | ((value & 0xFF) << shift)
        } else {
            value
        };
        Ok(1)
    }),
    ("ArraySetString", |s, vm, p| {
        let a = array(s, vm, p)?;
        let new = a.string_row(&vm.param_bytes(p, 3)?);
        *a.row(vm.param(p, 2)?)? = new;
        Ok(1)
    }),
    ("ArraySetArray", |s, vm, p| {
        let a = array(s, vm, p)?;
        let size = a.cellsize;
        let row = a.row(vm.param(p, 2)?)?;
        *row = input_row(vm, p, 3, size, vm.param_or(p, 4, -1)?)?;
        Ok(1)
    }),
    ("ArrayInsertCellBefore", |s, vm, p| {
        array_insert(s, vm, p, Kind::Cell, 0)
    }),
    ("ArrayInsertCellAfter", |s, vm, p| {
        array_insert(s, vm, p, Kind::Cell, 1)
    }),
    ("ArrayInsertStringBefore", |s, vm, p| {
        array_insert(s, vm, p, Kind::Str, 0)
    }),
    ("ArrayInsertStringAfter", |s, vm, p| {
        array_insert(s, vm, p, Kind::Str, 1)
    }),
    ("ArrayInsertArrayBefore", |s, vm, p| {
        array_insert(s, vm, p, Kind::Array, 0)
    }),
    ("ArrayInsertArrayAfter", |s, vm, p| {
        array_insert(s, vm, p, Kind::Array, 1)
    }),
    ("ArraySwap", |s, vm, p| {
        let a = array(s, vm, p)?;
        let (i, j) = (vm.param(p, 2)?, vm.param(p, 3)?);
        a.row(i)?;
        a.row(j)?;
        a.rows.swap(i as usize, j as usize);
        Ok(1)
    }),
    ("ArrayDeleteItem", |s, vm, p| {
        let a = array(s, vm, p)?;
        let i = vm.param(p, 2)?;
        a.row(i)?;
        a.rows.remove(i as usize);
        Ok(1)
    }),
    ("ArrayGetStringHandle", |s, vm, p| {
        let (handle, item) = (vm.param(p, 1)?, vm.param(p, 2)?);
        s.containers.arrays.get(handle)?.row(item)?;
        let c = &mut s.containers;
        let i = c.next_string_handle;
        c.next_string_handle = (i + 1) % MAX_STRING_HANDLES;
        if i < c.string_handles.len() {
            c.string_handles[i] = (handle, item);
        } else {
            c.string_handles.push((handle, item));
        }
        Ok(i as i32 + 1)
    }),
    ("ArrayFindString", |s, vm, p| {
        let text = vm.param_bytes(p, 2)?;
        let rows = &array(s, vm, p)?.rows;
        let i = rows.iter().position(|r| row_string(r) == text);
        Ok(i.map_or(-1, |i| i as i32))
    }),
    ("ArrayFindValue", |s, vm, p| {
        let v = vm.param(p, 2)?;
        let rows = &array(s, vm, p)?.rows;
        let i = rows.iter().position(|r| r.first() == Some(&v));
        Ok(i.map_or(-1, |i| i as i32))
    }),
    // celltrie.inc
    ("TrieCreate", |s, _, _| {
        let owner = s.containers.admit(0, 0)?;
        Ok(s.containers.tries.add_for(owner, Trie::new()))
    }),
    ("TrieDestroy", |s, vm, p| s.containers.tries.destroy(vm, p)),
    ("TrieClear", |s, vm, p| {
        s.containers.tries.get(vm.param(p, 1)?)?.clear();
        Ok(1)
    }),
    ("TrieKeyExists", |s, vm, p| {
        let t = s.containers.tries.get(vm.param(p, 1)?)?;
        Ok(i32::from(t.contains_key(&vm.param_bytes(p, 2)?)))
    }),
    ("TrieDeleteKey", |s, vm, p| {
        let t = s.containers.tries.get(vm.param(p, 1)?)?;
        Ok(i32::from(t.remove(&vm.param_bytes(p, 2)?).is_some()))
    }),
    ("TrieGetSize", |s, vm, p| {
        Ok(s.containers.tries.get(vm.param(p, 1)?)?.len() as i32)
    }),
    ("TrieSetCell", |s, vm, p| {
        let v = TrieValue::Cell(vm.param(p, 3)?);
        trie_set(s, vm, p, v, 4)
    }),
    ("TrieSetString", |s, vm, p| {
        let v = TrieValue::Str(vm.param_bytes(p, 3)?);
        trie_set(s, vm, p, v, 4)
    }),
    ("TrieSetArray", |s, vm, p| {
        let size = vm.param(p, 4)?;
        let Ok(n) = usize::try_from(size) else {
            return fail(format!("Invalid array size ({size})"));
        };
        let v = TrieValue::Array(read_cells(vm, vm.param(p, 3)?, n)?);
        trie_set(s, vm, p, v, 5)
    }),
    ("TrieGetCell", |s, vm, p| trie_get(s, vm, p, Kind::Cell)),
    ("TrieGetString", |s, vm, p| trie_get(s, vm, p, Kind::Str)),
    ("TrieGetArray", |s, vm, p| trie_get(s, vm, p, Kind::Array)),
    ("TrieSnapshotCreate", |s, vm, p| {
        let handle = vm.param(p, 1)?;
        let sizes = s.containers.tries.get(handle)?.keys();
        let bytes = sizes.map(|k| ENTRY_BYTES + k.len()).sum();
        let owner = s.containers.admit(0, bytes)?;
        let keys = s.containers.tries.get(handle)?.keys().cloned().collect();
        Ok(s.containers.snapshots.add_for(owner, keys))
    }),
    ("TrieSnapshotLength", |s, vm, p| {
        Ok(s.containers.snapshots.get(vm.param(p, 1)?)?.len() as i32)
    }),
    ("TrieSnapshotKeyBufferSize", |s, vm, p| {
        Ok(snapshot_key(s, vm, p)?.len() as i32 + 1)
    }),
    ("TrieSnapshotGetKey", |s, vm, p| {
        let key = snapshot_key(s, vm, p)?;
        put_bytes(vm, p, 3, key)
    }),
    ("TrieSnapshotDestroy", |s, vm, p| {
        s.containers.snapshots.destroy(vm, p)
    }),
    ("TrieIterCreate", |s, vm, p| {
        let handle = vm.param(p, 1)?;
        let sizes = s.containers.tries.get(handle)?.iter();
        let bytes = sizes.map(|(k, v)| v.bytes(k)).sum();
        let owner = s.containers.admit(0, bytes)?;
        let t = s.containers.tries.get(handle)?;
        let entries = t.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let iter = TrieIter { entries, pos: 0 };
        Ok(s.containers.iters.add_for(owner, iter))
    }),
    ("TrieIterEnded", |s, vm, p| {
        let it = s.containers.iters.get(vm.param(p, 1)?)?;
        Ok(i32::from(it.pos >= it.entries.len()))
    }),
    ("TrieIterNext", |s, vm, p| {
        let it = s.containers.iters.get(vm.param(p, 1)?)?;
        it.pos = (it.pos + 1).min(it.entries.len());
        Ok(1)
    }),
    ("TrieIterGetKey", |s, vm, p| {
        let it = s.containers.iters.get(vm.param(p, 1)?)?;
        match it.entries.get(it.pos) {
            Some((k, _)) => put_bytes(vm, p, 2, k),
            None => Ok(0),
        }
    }),
    ("TrieIterGetSize", |s, vm, p| {
        Ok(s.containers.iters.get(vm.param(p, 1)?)?.entries.len() as i32)
    }),
    ("TrieIterGetCell", |s, vm, p| {
        trie_iter_get(s, vm, p, Kind::Cell)
    }),
    ("TrieIterGetString", |s, vm, p| {
        trie_iter_get(s, vm, p, Kind::Str)
    }),
    ("TrieIterGetArray", |s, vm, p| {
        trie_iter_get(s, vm, p, Kind::Array)
    }),
    ("TrieIterDestroy", |s, vm, p| {
        s.containers.iters.destroy(vm, p)
    }),
    // cellstack.inc
    ("CreateStack", |s, vm, p| {
        let size = vm.param_or(p, 1, 1)?;
        if size <= 0 {
            return fail(format!("Invalid stack size ({size})"));
        }
        let owner = s.containers.admit(size as usize, 0)?;
        let stack = Stack {
            blocksize: size as usize,
            rows: Vec::new(),
        };
        Ok(s.containers.stacks.add_for(owner, stack))
    }),
    ("PushStackCell", |s, vm, p| stack_push(s, vm, p, Kind::Cell)),
    ("PushStackString", |s, vm, p| {
        stack_push(s, vm, p, Kind::Str)
    }),
    ("PushStackArray", |s, vm, p| {
        stack_push(s, vm, p, Kind::Array)
    }),
    ("PopStackCell", |s, vm, p| {
        let st = s.containers.stacks.get(vm.param(p, 1)?)?;
        let Some(row) = st.rows.last() else {
            return Ok(0);
        };
        let v = block_get(row, vm.param_or(p, 3, 0)?, vm.param_or(p, 4, 0)? != 0)?;
        st.rows.pop();
        let out = vm.param(p, 2)?;
        vm.write_cell(out, v)?;
        Ok(1)
    }),
    ("PopStackString", |s, vm, p| {
        let Some(row) = s.containers.stacks.get(vm.param(p, 1)?)?.rows.pop() else {
            return Ok(0);
        };
        let n = put_bytes(vm, p, 2, &row_string(&row))?;
        write_ref(vm, p, 4, n)?;
        Ok(1)
    }),
    ("PopStackArray", |s, vm, p| {
        let Some(row) = s.containers.stacks.get(vm.param(p, 1)?)?.rows.pop() else {
            return Ok(0);
        };
        let n = usize::try_from(vm.param_or(p, 3, -1)?).map_or(row.len(), |n| n.min(row.len()));
        let out = vm.param(p, 2)?;
        write_cells(vm, out, &row[..n])?;
        Ok(1)
    }),
    ("IsStackEmpty", |s, vm, p| {
        Ok(i32::from(
            s.containers.stacks.get(vm.param(p, 1)?)?.rows.is_empty(),
        ))
    }),
    ("DestroyStack", |s, vm, p| {
        s.containers.stacks.destroy(vm, p)
    }),
    // datapack.inc
    ("CreateDataPack", |s, _, _| {
        let owner = s.containers.admit(0, 0)?;
        Ok(s.containers.packs.add_for(owner, DataPack::default()))
    }),
    ("WritePackCell", |s, vm, p| {
        pack_write(s, vm, p, PackItem::Cell(vm.param(p, 2)?))?;
        Ok(1)
    }),
    ("WritePackFloat", |s, vm, p| {
        pack_write(s, vm, p, PackItem::Float(vm.param(p, 2)?))?;
        Ok(1)
    }),
    ("WritePackString", |s, vm, p| {
        let text = vm.param_bytes(p, 2)?;
        let n = text.len() as i32;
        pack_write(s, vm, p, PackItem::Str(text))?;
        Ok(n)
    }),
    ("ReadPackCell", |s, vm, p| match pack(s, vm, p)?.read()? {
        PackItem::Cell(v) => Ok(v),
        _ => pack_mismatch(),
    }),
    ("ReadPackFloat", |s, vm, p| {
        match pack(s, vm, p)?.read()? {
            PackItem::Float(v) => Ok(v),
            _ => pack_mismatch(),
        }
    }),
    ("ReadPackString", |s, vm, p| {
        match pack(s, vm, p)?.read()? {
            PackItem::Str(v) => put_bytes(vm, p, 2, &v),
            _ => pack_mismatch(),
        }
    }),
    ("ResetPack", |s, vm, p| {
        let clear = vm.param_or(p, 2, 0)? != 0;
        let d = pack(s, vm, p)?;
        d.pos = 0;
        if clear {
            d.items.clear();
        }
        Ok(1)
    }),
    ("GetPackPosition", |s, vm, p| Ok(pack(s, vm, p)?.pos as i32)),
    ("SetPackPosition", |s, vm, p| {
        let d = pack(s, vm, p)?;
        let pos = vm.param(p, 2)?;
        match usize::try_from(pos) {
            Ok(i) if i <= d.items.len() => d.pos = i,
            _ => return fail(format!("Invalid DataPack position, {pos} is out of bounds")),
        }
        Ok(1)
    }),
    ("IsPackEnded", |s, vm, p| {
        let d = pack(s, vm, p)?;
        Ok(i32::from(d.pos >= d.items.len()))
    }),
    ("DestroyDataPack", |s, vm, p| {
        s.containers.packs.destroy(vm, p)
    }),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_runs_out_of_array_memory_alone_and_gets_it_back() {
        let mut c = ContainerStore::new();
        let make = |c: &mut ContainerStore, owner| {
            let array = CellArray {
                cellsize: 1024,
                rows: Vec::new(),
            };
            c.arrays.add_for(owner, array)
        };
        let handles: Vec<i32> = (0..4).map(|_| make(&mut c, 1)).collect();
        let mut rows = 0;
        while c.grow_array(handles[rows % 4], 1).is_ok() {
            let array = c.arrays.get(handles[rows % 4]).unwrap();
            array.rows.push(vec![0; 1024]);
            rows += 1;
        }
        assert_eq!(rows, MAX_PLUGIN_BYTES / row_bytes(1024));
        let other = make(&mut c, 2);
        assert!(c.grow_array(other, 1000).is_ok());

        c.arrays.get(handles[0]).unwrap().rows.clear();
        c.arrays.remove(handles[1]);
        assert!(c.grow_array(handles[2], rows / 2).is_ok());
        assert!(c.grow_array(handles[2], rows * 3 / 4).is_err());
        assert!(c.grow_array(handles[2], usize::MAX).is_err());
    }
    #[test]
    fn containers_without_contents_and_with_huge_rows_count_too() {
        let mut c = ContainerStore::new();
        assert!(c.admit(i32::MAX as usize, 0).is_err());
        let mut made = 0;
        while let Ok(owner) = c.admit(0, 0) {
            c.tries.add_for(owner, Trie::new());
            made += 1;
        }
        assert_eq!(made, MAX_PLUGIN_BYTES / ENTRY_BYTES);
        c.tries.remove(7);
        c.tries.remove(5);
        assert_eq!(c.admit(0, 0).unwrap(), 0);
        assert_eq!(c.tries.add_for(0, Trie::new()), 5, "the lowest free number");
    }
}
