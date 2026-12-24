//! `sorting.inc` and the sorts of `cellarray.inc`.

use std::cmp::Ordering;

use crate::containers::{read_cells, row_string, write_cells};
use crate::natives::{AmxxHostState, AmxxNativeDispatch};
use crate::plugins::Arg;
use crate::table::{NativeFn, StateFn};
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

/// `SortMethod` of `sorting.inc`.
const DESCENDING: i32 = 1;
const RANDOM: i32 = 2;

/// `SortType` of `sorting.inc`.
const TYPE_FLOAT: i32 = 1;
const TYPE_STRING: i32 = 2;

/// A sort that takes any answers of a plugin's function, contradictory ones as well.
fn merge_sort<T: Copy>(items: &mut [T], less: &mut impl FnMut(&[T], T, T) -> bool) {
    let mut width = 1;
    while width < items.len() {
        for start in (0..items.len()).step_by(width * 2) {
            let mid = (start + width).min(items.len());
            let end = (mid + width).min(items.len());
            let mut merged = Vec::with_capacity(end - start);
            let (mut a, mut b) = (start, mid);
            while a < mid && b < end {
                if less(items, items[b], items[a]) {
                    merged.push(items[b]);
                    b += 1;
                } else {
                    merged.push(items[a]);
                    a += 1;
                }
            }
            merged.extend_from_slice(&items[a..mid]);
            merged.extend_from_slice(&items[b..end]);
            items[start..end].copy_from_slice(&merged);
        }
        width *= 2;
    }
}

fn arrange<T>(
    s: &mut AmxxHostState,
    items: &mut [T],
    order: i32,
    cmp: impl Fn(&T, &T) -> Ordering,
) {
    match order {
        RANDOM => {
            for i in (1..items.len()).rev() {
                items.swap(i, (s.next_rng_u64() % (i as u64 + 1)) as usize);
            }
        }
        DESCENDING => items.sort_by(|a, b| cmp(b, a)),
        _ => items.sort_by(cmp),
    }
}

fn float_order(a: i32, b: i32) -> Ordering {
    f32::from_bits(a as u32).total_cmp(&f32::from_bits(b as u32))
}

/// Addresses of the rows of a two-dimensional array: every head cell holds the distance to its
/// row.
fn row_addresses(vm: &PawnVm, addr: i32, count: usize) -> Result<Vec<i32>, AmxError> {
    let cells = read_cells(vm, addr, count)?;
    Ok(cells
        .iter()
        .enumerate()
        .map(|(i, off)| addr.wrapping_add(i as i32 * 4).wrapping_add(*off))
        .collect())
}

/// Puts the rows into a new order by their head cells.
fn write_rows(vm: &mut PawnVm, addr: i32, rows: &[i32]) -> Result<(), AmxError> {
    let cells: Vec<i32> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| row.wrapping_sub(addr.wrapping_add(i as i32 * 4)))
        .collect();
    write_cells(vm, addr, &cells)
}

fn sort_cells(
    s: &mut AmxxHostState,
    vm: &mut PawnVm,
    p: i32,
    cmp: fn(i32, i32) -> Ordering,
) -> Res {
    let (addr, n) = (vm.param(p, 1)?, vm.param(p, 2)?.max(0) as usize);
    let mut cells = read_cells(vm, addr, n)?;
    arrange(s, &mut cells, vm.param_or(p, 3, 0)?, |a, b| cmp(*a, *b));
    write_cells(vm, addr, &cells)?;
    Ok(1)
}

pub(crate) const NATIVES: &[(&str, StateFn)] = &[
    ("SortIntegers", |s, vm, p| {
        sort_cells(s, vm, p, |a, b| a.cmp(&b))
    }),
    ("SortFloats", |s, vm, p| sort_cells(s, vm, p, float_order)),
    ("SortStrings", |s, vm, p| {
        let (addr, n) = (vm.param(p, 1)?, vm.param(p, 2)?.max(0) as usize);
        let mut rows = row_addresses(vm, addr, n)?
            .into_iter()
            .map(|row| Ok((vm.get_bytes(row)?, row)))
            .collect::<Result<Vec<_>, AmxError>>()?;
        arrange(s, &mut rows, vm.param_or(p, 3, 0)?, |a, b| a.0.cmp(&b.0));
        let rows: Vec<i32> = rows.into_iter().map(|r| r.1).collect();
        write_rows(vm, addr, &rows)?;
        Ok(1)
    }),
    ("SortADTArray", |s, vm, p| {
        let (handle, order, kind) = (vm.param(p, 1)?, vm.param(p, 2)?, vm.param(p, 3)?);
        let mut rows = std::mem::take(&mut s.containers.arrays.get(handle)?.rows);
        arrange(s, &mut rows, order, |a, b| match kind {
            TYPE_STRING => row_string(a).cmp(&row_string(b)),
            TYPE_FLOAT => float_order(a[0], b[0]),
            _ => a[0].cmp(&b[0]),
        });
        s.containers.arrays.get(handle)?.rows = rows;
        Ok(1)
    }),
];

/// A comparison function of the running plugin with the extra data it gets.
struct Compare {
    func: String,
    data: [Arg; 2],
}

impl Compare {
    fn new(vm: &PawnVm, p: i32, func: usize) -> Result<Self, AmxError> {
        let name = vm.param_string(p, func)?;
        if vm.find_public(&name).is_none() {
            return Err(AmxError::Native(format!(
                "The public function \"{name}\" was not found."
            )));
        }
        let data = [
            Arg::Cell(vm.param_or(p, func + 1, 0)?),
            Arg::Cell(vm.param_or(p, func + 2, 0)?),
        ];
        Ok(Self { func: name, data })
    }

    /// True when `a` goes before `b`. A function that fails (which is logged) says "equal".
    fn less(
        &self,
        d: &mut AmxxNativeDispatch<'_, '_>,
        vm: &mut PawnVm,
        a: Arg,
        b: Arg,
        array: i32,
    ) -> bool {
        let [data, size] = self.data.clone();
        let mut args = [a, b, Arg::Cell(array), data, size];
        let me = d.plugin_idx;
        d.call_public(vm, me, &self.func, &mut args)
            .is_some_and(|r| r < 0)
    }
}

pub(crate) const HOST_NATIVES: &[(&str, NativeFn)] = &[
    ("SortCustom1D", |d, vm, p| {
        let (addr, n) = (vm.param(p, 1)?, vm.param(p, 2)?.max(0) as usize);
        let compare = Compare::new(vm, p, 3)?;
        let mut cells = read_cells(vm, addr, n)?;
        merge_sort(&mut cells, &mut |now, a, b| {
            write_cells(vm, addr, now).is_ok()
                && compare.less(d, vm, Arg::Cell(a), Arg::Cell(b), addr)
        });
        write_cells(vm, addr, &cells)?;
        Ok(1)
    }),
    ("SortCustom2D", |d, vm, p| {
        let (addr, n) = (vm.param(p, 1)?, vm.param(p, 2)?.max(0) as usize);
        let compare = Compare::new(vm, p, 3)?;
        let mut rows = row_addresses(vm, addr, n)?;
        merge_sort(&mut rows, &mut |now, a, b| {
            write_rows(vm, addr, now).is_ok()
                && compare.less(d, vm, Arg::Cell(a), Arg::Cell(b), addr)
        });
        write_rows(vm, addr, &rows)?;
        Ok(1)
    }),
    ("ArraySort", |d, vm, p| {
        let handle = vm.param(p, 1)?;
        let compare = Compare::new(vm, p, 2)?;
        let n = d.state.containers.arrays.get(handle)?.rows.len() as i32;
        let mut order: Vec<i32> = (0..n).collect();
        merge_sort(&mut order, &mut |_, a, b| {
            compare.less(d, vm, Arg::Cell(handle), Arg::Cell(a), b)
        });
        reorder(d.state, handle, &order)
    }),
    ("ArraySortEx", |d, vm, p| {
        let handle = vm.param(p, 1)?;
        let compare = Compare::new(vm, p, 2)?;
        let array = d.state.containers.arrays.get(handle)?;
        let rows = array.rows.clone();
        let single = array.cellsize == 1;
        let arg = |i: i32| {
            let row = &rows[i as usize];
            if single {
                Arg::Cell(row[0])
            } else {
                Arg::Cells(row.clone(), None)
            }
        };
        let mut order: Vec<i32> = (0..rows.len() as i32).collect();
        let [data, size] = compare.data.clone();
        merge_sort(&mut order, &mut |_, a, b| {
            let mut args = [
                Arg::Cell(handle),
                arg(a),
                arg(b),
                data.clone(),
                size.clone(),
            ];
            let me = d.plugin_idx;
            d.call_public(vm, me, &compare.func, &mut args)
                .is_some_and(|r| r < 0)
        });
        reorder(d.state, handle, &order)
    }),
];

fn reorder(s: &mut AmxxHostState, handle: i32, order: &[i32]) -> Res {
    let rows = &mut s.containers.arrays.get(handle)?.rows;
    // The comparison function may have changed the array.
    if rows.len() == order.len() {
        *rows = order.iter().map(|&i| rows[i as usize].clone()).collect();
    }
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sort_survives_contradictory_answers() {
        let mut v = [3, 1, 2, 5, 4];
        merge_sort(&mut v, &mut |_, a, b| a < b);
        assert_eq!(v, [1, 2, 3, 4, 5]);
        merge_sort(&mut v, &mut |_, _, _| true);
        v.sort_unstable();
        assert_eq!(v, [1, 2, 3, 4, 5]);
    }
}
