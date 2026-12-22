//! Compares two traces of one script, command by command, against the noise floor that further
//! retail traces give.
//!
//! A state field whose value differs between retail runs anywhere is *noisy* and labelled so;
//! see [`within`] for what then still counts. Other fields are compared exactly (within
//! [`tolerance`]). Sounds, events
//! and messages are aligned in order by what they are; a parameter or an arrival offset that
//! already varies between retail runs is judged against the retail values.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::script::Expect;
use crate::trace::{Item, Trace, Value};

/// Commands each side of a command whose retail values count for a noisy field.
const WINDOW: i64 = 2;
/// Commands each side within which disagreeing retail runs make a field random at a command.
const RANDOM_WINDOW: i64 = 50;
/// Arrival offset, in commands, that is never a difference (server frame phase).
const TIMING_SLACK: i64 = 2;

/// Messages the game sends on its own clock: their arrival says when the player joined.
const PERIODIC: &[&str] = &["Account", "HealthInfo", "StatusIcon"];

/// Fields that are reported even without a sample.
const REQUIRED: &[&str] = &[
    "punch.pitch",
    "punch.yaw",
    "punch.roll",
    "origin.x",
    "origin.y",
    "origin.z",
    "velocity.x",
    "velocity.y",
    "velocity.z",
    "view_ofs.z",
    "weapon_id",
    "clip",
    "ammo",
    "weapon_state",
    "next_attack",
    "next_primary",
    "next_secondary",
    "time_idle",
    "weaponanim",
    "health",
    "armour",
    "money",
    "maxspeed",
    "fov",
];

/// Largest difference that is the wire encoding and not the game.
pub fn tolerance(field: &str) -> f64 {
    if field.contains("origin") {
        0.5
    } else if field.starts_with("velocity") {
        0.2
    } else if field.starts_with("punch") {
        0.02
    } else if field.ends_with(".pitch") {
        // One step of a 16-bit angle, a third of it for the model.
        0.01
    } else {
        0.002
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldRow {
    pub field: String,
    /// Commands where both traces have an answer and one of them has the field.
    pub samples: usize,
    pub differing: usize,
    pub first: Option<i64>,
    /// Mean and largest absolute difference over the differing samples of numbers.
    pub mean: f64,
    pub max: f64,
    /// Largest difference between retail runs; `None` when they agree everywhere.
    pub noise: Option<f64>,
    /// The first differing values, `retail` then `other`.
    pub example: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListRow {
    pub cat: String,
    pub key: String,
    pub retail: usize,
    pub other: usize,
    /// Items of one trace with no partner in the other.
    pub missing: usize,
    pub extra: usize,
    /// Partner pairs whose arrival is further apart than the retail runs are.
    pub late: usize,
    pub max_offset: i64,
    /// Parameter name to (pairs differing, first retail value, first other value).
    pub params: BTreeMap<String, (usize, String, String)>,
    pub first: Option<i64>,
    /// The retail runs already vary here.
    pub noisy: bool,
}

impl ListRow {
    pub fn differs(&self) -> bool {
        self.missing + self.extra + self.late > 0 || !self.params.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub fields: Vec<FieldRow>,
    pub lists: Vec<ListRow>,
    /// What was not measured, and why.
    pub not_checked: Vec<String>,
    /// Commands where both traces have a sample.
    pub common: usize,
    pub retail_runs: usize,
    /// How far apart the two players stood at the sync point. `origin` is compared relative
    /// to it, so this is where a different start shows; `None` without both positions.
    pub start_offset: Option<f64>,
}

impl Report {
    pub fn differences(&self) -> usize {
        self.fields.iter().filter(|f| f.differing > 0).count()
            + self.lists.iter().filter(|l| l.differs()).count()
    }

    /// 0 everything checked and equal, 1 differences, 2 something not checked and no
    /// difference found.
    pub fn exit_code(&self) -> u8 {
        if self.common == 0 {
            2
        } else if self.differences() > 0 {
            1
        } else if !self.not_checked.is_empty() {
            2
        } else {
            0
        }
    }
}

fn distance(a: &Value, b: &Value) -> Option<f64> {
    match (a, b) {
        (Value::Num(a), Value::Num(b)) => Some((a - b).abs()),
        _ => None,
    }
}

fn same(a: Option<&Value>, b: Option<&Value>, tol: f64) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => distance(a, b).map_or(a == b, |d| d <= tol),
        (None, None) => true,
        _ => false,
    }
}

/// Fields that name one of several states: a random one may be any the retail runs showed.
fn categorical(field: &str) -> bool {
    matches!(
        field,
        "weaponanim" | "body.sequence" | "body.gaitsequence" | "viewmodel" | "body.weaponmodel"
    )
}

/// The retail values of `field` within `window` commands of `cmd`.
fn around<'a>(
    retail: &'a [&Trace],
    field: &'a str,
    cmd: i64,
    window: i64,
) -> impl Iterator<Item = Option<&'a Value>> {
    retail
        .iter()
        .flat_map(move |t| t.samples.range(cmd - window..=cmd + window))
        .map(move |(_, s)| s.get(field))
}

/// How far apart the retail runs are near `cmd`: `None` when they agree there.
fn spread_near(retail: &[&Trace], field: &str, cmd: i64, tol: f64) -> Option<f64> {
    let [first, rest @ ..] = retail else {
        return None;
    };
    let mut spread = None;
    for other in rest {
        for (c, sample) in first
            .samples
            .range(cmd - RANDOM_WINDOW..=cmd + RANDOM_WINDOW)
        {
            let Some(theirs) = other.samples.get(c) else {
                continue;
            };
            let (x, y) = (sample.get(field), theirs.get(field));
            if !same(x, y, tol) {
                let d = x.zip(y).and_then(|(x, y)| distance(x, y)).unwrap_or(0.0);
                spread = Some(f64::max(spread.unwrap_or(0.0), d));
            }
        }
    }
    spread
}

/// Whether a noisy field's `value` at `cmd` is something retail does there. Where the retail
/// runs agree nearby it has to be a value they showed within [`WINDOW`]; where they do not, a
/// number may be as far from those as the runs are from each other, and a state may be any
/// that retail showed at all.
fn within(value: Option<&Value>, retail: &[&Trace], field: &str, cmd: i64, tol: f64) -> bool {
    let random = spread_near(retail, field, cmd, tol);
    let slack = tol + random.unwrap_or(0.0);
    let near = around(retail, field, cmd, WINDOW).any(|x| match (value, x) {
        (Some(Value::Num(v)), Some(Value::Num(x))) if !categorical(field) => (v - x).abs() <= slack,
        (v, x) => same(v, x, tol),
    });
    near || (random.is_some()
        && categorical(field)
        && retail
            .iter()
            .any(|t| t.samples.values().any(|s| s.get(field) == value)))
}

fn field_row(name: &str, a: &Trace, b: &Trace, noise: &[&Trace]) -> FieldRow {
    let tol = tolerance(name);
    let mut retail: Vec<&Trace> = vec![a];
    retail.extend_from_slice(noise);
    let mut spread = 0.0f64;
    let mut noisy = false;
    for other in noise {
        for (cmd, sa) in &a.samples {
            let Some(so) = other.samples.get(cmd) else {
                continue;
            };
            let (x, y) = (sa.get(name), so.get(name));
            if !same(x, y, tol) {
                noisy = true;
                if let Some((x, y)) = x.zip(y) {
                    spread = spread.max(distance(x, y).unwrap_or(0.0));
                }
            }
        }
    }
    let mut row = FieldRow {
        field: name.to_string(),
        samples: 0,
        differing: 0,
        first: None,
        mean: 0.0,
        max: 0.0,
        noise: noisy.then_some(spread),
        example: None,
    };
    let mut numbers = 0;
    for (&cmd, sa) in &a.samples {
        let Some(sb) = b.samples.get(&cmd) else {
            continue;
        };
        let (x, y) = (sa.get(name), sb.get(name));
        if x.is_none() && y.is_none() {
            continue;
        }
        row.samples += 1;
        // Which way a kick goes is a coin retail tosses: there only its size is judged.
        let mirrored = match y {
            Some(Value::Num(v)) if noisy && name == "punch.yaw" => Some(Value::Num(-v)),
            _ => None,
        };
        let allowed =
            |y: Option<&Value>| same(x, y, tol) || (noisy && within(y, &retail, name, cmd, tol));
        let differs = !allowed(y) && !mirrored.as_ref().is_some_and(|m| allowed(Some(m)));
        if !differs {
            continue;
        }
        row.differing += 1;
        if row.first.is_none() {
            row.first = Some(cmd);
            let text = |v: Option<&Value>| v.map_or("absent".to_string(), |v| v.to_string());
            row.example = Some((text(x), text(y)));
        }
        if let Some(d) = x.zip(y).and_then(|(x, y)| distance(x, y)) {
            numbers += 1;
            row.mean += d;
            row.max = row.max.max(d);
        }
    }
    if numbers > 0 {
        row.mean /= f64::from(numbers);
    }
    row
}

/// Longest common subsequence of two key sequences: the index pairs that match.
fn align(a: &[&Item], b: &[&Item]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    let mut table = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[at(i, j)] = if a[i].key == b[j].key {
                table[at(i + 1, j + 1)] + 1
            } else {
                table[at(i + 1, j)].max(table[at(i, j + 1)])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if a[i].key == b[j].key {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if table[at(i + 1, j)] >= table[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// The items of one category grouped by key, in arrival order.
fn by_key<'a>(trace: &'a Trace, cat: &str) -> BTreeMap<&'a str, Vec<&'a Item>> {
    let mut out: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for item in trace.items.iter().filter(|i| i.cat == cat) {
        out.entry(item.key.as_str()).or_default().push(item);
    }
    out
}

fn list_row(cat: &str, key: &str, a: &[&Item], b: &[&Item], noise: &[Vec<&Item>]) -> ListRow {
    let mut retail_offset = 0;
    let mut retail_count_spread = false;
    let mut noisy_params = BTreeSet::new();
    for other in noise {
        retail_count_spread |= other.len() != a.len();
        for (i, j) in align(a, other) {
            retail_offset = retail_offset.max((a[i].cmd - other[j].cmd).abs());
            for name in a[i].params.keys().chain(other[j].params.keys()) {
                if a[i].params.get(name) != other[j].params.get(name) {
                    noisy_params.insert(name.clone());
                }
            }
        }
    }
    let pairs = align(a, b);
    let kind = key.split(' ').next().unwrap_or(key);
    let mut row = ListRow {
        cat: cat.to_string(),
        key: key.to_string(),
        retail: a.len(),
        other: b.len(),
        missing: a.len() - pairs.len(),
        extra: b.len() - pairs.len(),
        late: 0,
        max_offset: 0,
        params: BTreeMap::new(),
        first: None,
        noisy: retail_count_spread || !noisy_params.is_empty(),
    };
    // A periodic message whose phase puts its last one after the end of the other capture.
    if PERIODIC.contains(&kind) && !pairs.is_empty() {
        if row.missing == 1 && !pairs.iter().any(|p| p.0 == a.len() - 1) {
            row.missing = 0;
        }
        if row.extra == 1 && !pairs.iter().any(|p| p.1 == b.len() - 1) {
            row.extra = 0;
        }
    }
    // A count retail itself varies is only a difference outside the retail counts.
    if retail_count_spread {
        let counts = noise.iter().map(Vec::len).chain([a.len()]);
        let (lo, hi) = counts.fold((usize::MAX, 0), |(lo, hi), c| (lo.min(c), hi.max(c)));
        if (lo..=hi).contains(&b.len()) {
            row.missing = 0;
            row.extra = 0;
        }
    }
    let allowed = retail_offset + TIMING_SLACK;
    let mut note = |cmd: i64| row_first(&mut row.first, cmd);
    for &(i, j) in &pairs {
        let offset = (a[i].cmd - b[j].cmd).abs();
        row.max_offset = row.max_offset.max(offset);
        if offset > allowed && !PERIODIC.contains(&kind) {
            row.late += 1;
            note(a[i].cmd);
        }
        let names: BTreeSet<&String> = a[i].params.keys().chain(b[j].params.keys()).collect();
        for name in names {
            let (x, y) = (a[i].params.get(name), b[j].params.get(name));
            if same(x, y, 0.002) || (noisy_params.contains(name) && retail_like(name, y, a, noise))
            {
                continue;
            }
            let text = |v: Option<&Value>| v.map_or("absent".to_string(), |v| v.to_string());
            let entry = row
                .params
                .entry(name.clone())
                .or_insert_with(|| (0, text(x), text(y)));
            entry.0 += 1;
            note(a[i].cmd);
        }
    }
    if row.missing + row.extra > 0 {
        let matched_a: BTreeSet<usize> = pairs.iter().map(|p| p.0).collect();
        let matched_b: BTreeSet<usize> = pairs.iter().map(|p| p.1).collect();
        let lone_a = (0..a.len())
            .filter(|i| !matched_a.contains(i))
            .map(|i| a[i].cmd);
        let lone_b = (0..b.len())
            .filter(|j| !matched_b.contains(j))
            .map(|j| b[j].cmd);
        for cmd in lone_a.chain(lone_b) {
            row_first(&mut row.first, cmd);
        }
    }
    row
}

fn row_first(first: &mut Option<i64>, cmd: i64) {
    *first = Some(first.map_or(cmd, |f| f.min(cmd)));
}

/// Whether `value` of a noisy parameter is inside what the retail runs showed for this key.
fn retail_like(name: &str, value: Option<&Value>, a: &[&Item], noise: &[Vec<&Item>]) -> bool {
    let seen: Vec<&Value> = a
        .iter()
        .chain(noise.iter().flatten())
        .filter_map(|i| i.params.get(name))
        .collect();
    match value {
        Some(Value::Num(v)) => {
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for x in &seen {
                if let Value::Num(n) = x {
                    lo = lo.min(*n);
                    hi = hi.max(*n);
                }
            }
            *v >= lo && *v <= hi
        }
        Some(v) => seen.contains(&v),
        None => false,
    }
}

/// Why `trace` does not show what the script was written to do.
pub fn unmet(trace: &Trace, expect: &[Expect]) -> Vec<String> {
    let num = |s: &crate::trace::Fields, k: &str| match s.get(k) {
        Some(Value::Num(v)) => Some(*v),
        _ => None,
    };
    expect
        .iter()
        .filter_map(|e| match e {
            Expect::Weapon(id) => (!trace
                .samples
                .values()
                .any(|s| num(s, "weapon_id") == Some(f64::from(*id))))
            .then(|| format!("weapon {id} was never held")),
            Expect::Damage => {
                let start = num(&trace.start, "health");
                (!trace
                    .samples
                    .values()
                    .any(|s| num(s, "health").zip(start).is_some_and(|(h, s)| h < s)))
                .then(|| "no health was lost".to_string())
            }
        })
        .collect()
}

/// Compares `other` with the retail trace `a`; `noise` are further retail traces.
pub fn compare(a: &Trace, other: &Trace, noise: &[&Trace]) -> Report {
    let mut report = Report {
        common: a
            .samples
            .keys()
            .filter(|c| other.samples.contains_key(c))
            .count(),
        retail_runs: 1 + noise.len(),
        start_offset: start_offset(a, other),
        ..Report::default()
    };
    let mut names: BTreeSet<&str> = REQUIRED.iter().copied().collect();
    for trace in [a, other] {
        for sample in trace.samples.values() {
            names.extend(sample.keys().map(String::as_str));
        }
    }
    for name in names {
        let row = field_row(name, a, other, noise);
        if row.samples == 0 {
            report.not_checked.push(format!("{name}: no samples"));
        }
        report.fields.push(row);
    }

    let mut cats: BTreeSet<&str> = ["sound", "sound(others)", "event(others)", "msg"].into();
    cats.extend(a.items.iter().chain(&other.items).map(|i| i.cat.as_str()));
    for cat in cats {
        let (ga, gb) = (by_key(a, cat), by_key(other, cat));
        let gn: Vec<_> = noise.iter().map(|t| by_key(t, cat)).collect();
        let keys: BTreeSet<&str> = ga.keys().chain(gb.keys()).copied().collect();
        if keys.is_empty() {
            report
                .not_checked
                .push(format!("{cat}: none in either trace"));
        }
        let empty = Vec::new();
        for key in keys {
            let others: Vec<Vec<&Item>> = gn
                .iter()
                .map(|g| g.get(key).cloned().unwrap_or_default())
                .collect();
            report.lists.push(list_row(
                cat,
                key,
                ga.get(key).unwrap_or(&empty),
                gb.get(key).unwrap_or(&empty),
                &others,
            ));
        }
    }
    report
}

/// The distance between where the two traces' players stood at the sync point.
fn start_offset(a: &Trace, b: &Trace) -> Option<f64> {
    let mut sum = 0.0;
    for name in ["origin.x", "origin.y", "origin.z"] {
        let (Some(Value::Num(x)), Some(Value::Num(y))) = (a.start.get(name), b.start.get(name))
        else {
            return None;
        };
        sum += (x - y) * (x - y);
    }
    Some(sum.sqrt())
}

/// The text table of a report.
pub fn format(report: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} common samples, {} retail run(s)",
        report.common, report.retail_runs
    );
    if let Some(d) = report.start_offset {
        let _ = writeln!(out, "start positions {d:.3} units apart");
    }
    let _ = writeln!(
        out,
        "{:<26} {:>7} {:>6} {:>6} {:>10} {:>10}  note",
        "field", "samples", "diff", "first", "mean", "max"
    );
    for f in &report.fields {
        let mut note = String::new();
        if f.samples == 0 {
            note.push_str("NOT CHECKED");
        }
        if let Some(n) = f.noise {
            let _ = write!(note, "noisy in retail (spread {n:.3}) ");
        }
        if let Some((a, b)) = &f.example {
            let _ = write!(note, "retail={a} other={b}");
        }
        let first = f.first.map_or("-".to_string(), |c| c.to_string());
        let _ = writeln!(
            out,
            "{:<26} {:>7} {:>6} {:>6} {:>10.3} {:>10.3}  {note}",
            f.field, f.samples, f.differing, first, f.mean, f.max
        );
    }
    let _ = writeln!(
        out,
        "\n{:<14} {:<46} {:>6} {:>6} {:>7} {:>5} {:>4} {:>6}  note",
        "list", "what", "retail", "other", "missing", "extra", "late", "first"
    );
    for l in &report.lists {
        let mut note = String::new();
        if l.noisy {
            note.push_str("noisy in retail ");
        }
        if l.max_offset > 0 {
            let _ = write!(note, "offset<={} ", l.max_offset);
        }
        for (name, (count, a, b)) in &l.params {
            let _ = write!(note, "{name}({count}): {a} -> {b}; ");
        }
        let first = l.first.map_or("-".to_string(), |c| c.to_string());
        let _ = writeln!(
            out,
            "{:<14} {:<46} {:>6} {:>6} {:>7} {:>5} {:>4} {:>6}  {note}",
            l.cat, l.key, l.retail, l.other, l.missing, l.extra, l.late, first
        );
    }
    for n in &report.not_checked {
        let _ = writeln!(out, "NOT CHECKED: {n}");
    }
    let _ = writeln!(out, "{} rows differ", report.differences());
    out
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The report as one JSON object.
pub fn to_json(report: &Report) -> String {
    let opt = |v: Option<i64>| v.map_or("null".to_string(), |v| v.to_string());
    let num = |v: f64| {
        if v.is_finite() {
            v.to_string()
        } else {
            "null".to_string()
        }
    };
    let fields: Vec<String> = report
        .fields
        .iter()
        .map(|f| {
            format!(
                "{{\"field\":{},\"samples\":{},\"differing\":{},\"first\":{},\"mean\":{},\"max\":{},\"noise\":{},\"retail\":{},\"other\":{}}}",
                quote(&f.field),
                f.samples,
                f.differing,
                opt(f.first),
                num(f.mean),
                num(f.max),
                f.noise.map_or("null".to_string(), num),
                f.example.as_ref().map_or("null".to_string(), |e| quote(&e.0)),
                f.example.as_ref().map_or("null".to_string(), |e| quote(&e.1)),
            )
        })
        .collect();
    let lists: Vec<String> = report
        .lists
        .iter()
        .map(|l| {
            let params: Vec<String> = l
                .params
                .iter()
                .map(|(n, (c, a, b))| {
                    format!("{}:{{\"count\":{c},\"retail\":{},\"other\":{}}}", quote(n), quote(a), quote(b))
                })
                .collect();
            format!(
                "{{\"cat\":{},\"key\":{},\"retail\":{},\"other\":{},\"missing\":{},\"extra\":{},\"late\":{},\"max_offset\":{},\"first\":{},\"noisy\":{},\"params\":{{{}}}}}",
                quote(&l.cat),
                quote(&l.key),
                l.retail,
                l.other,
                l.missing,
                l.extra,
                l.late,
                l.max_offset,
                opt(l.first),
                l.noisy,
                params.join(",")
            )
        })
        .collect();
    let not_checked: Vec<String> = report.not_checked.iter().map(|s| quote(s)).collect();
    format!(
        "{{\"common_samples\":{},\"start_offset\":{},\"retail_runs\":{},\"differences\":{},\"fields\":[{}],\"lists\":[{}],\"not_checked\":[{}]}}",
        report.common,
        report
            .start_offset
            .map_or("null".to_string(), |d| d.to_string()),
        report.retail_runs,
        report.differences(),
        fields.join(","),
        lists.join(","),
        not_checked.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::Fields;

    fn item(cmd: i64, cat: &str, key: &str, pitch: f64) -> Item {
        Item {
            cmd,
            cat: cat.to_string(),
            key: key.to_string(),
            params: [("pitch".to_string(), Value::Num(pitch))].into(),
        }
    }

    /// A trace with every required field and one item in every list.
    fn trace() -> Trace {
        let sample: Fields = REQUIRED
            .iter()
            .map(|f| (f.to_string(), Value::Num(1.0)))
            .collect();
        Trace {
            samples: (0..20).map(|c| (c, sample.clone())).collect(),
            items: ["sound", "sound(others)", "event(others)", "msg"]
                .iter()
                .map(|c| item(5, c, "x", 100.0))
                .collect(),
            ..Trace::default()
        }
    }

    fn set(t: &mut Trace, cmd: i64, field: &str, v: f64) {
        t.samples
            .get_mut(&cmd)
            .unwrap()
            .insert(field.to_string(), Value::Num(v));
    }

    fn row<'a>(r: &'a Report, field: &str) -> &'a FieldRow {
        r.fields.iter().find(|f| f.field == field).unwrap()
    }

    #[test]
    fn identical_traces_have_no_differences() {
        let t = trace();
        let r = compare(&t, &t.clone(), &[&t]);
        assert_eq!((r.differences(), r.exit_code()), (0, 0), "{}", format(&r));
        assert_eq!(row(&r, "clip").samples, 20);
    }

    #[test]
    fn an_injected_difference_is_found() {
        let a = trace();
        let mut b = a.clone();
        set(&mut b, 7, "punch.pitch", -1.0);
        set(&mut b, 9, "punch.pitch", -3.0);
        b.items[0].cmd = 12;
        b.items[1]
            .params
            .insert("pitch".to_string(), Value::Num(90.0));
        b.items.remove(2);
        let r = compare(&a, &b, &[]);
        let p = row(&r, "punch.pitch");
        assert_eq!(
            (p.differing, p.first, p.mean, p.max),
            (2, Some(7), 3.0, 4.0)
        );
        let list = |cat: &str| r.lists.iter().find(|l| l.cat == cat).unwrap();
        assert_eq!((list("sound").late, list("sound").max_offset), (1, 7));
        assert_eq!(list("sound(others)").params["pitch"].0, 1);
        assert_eq!(list("event(others)").missing, 1);
        assert_eq!((r.differences(), r.exit_code()), (4, 1));
        assert!(to_json(&r).contains("\"field\":\"punch.pitch\",\"samples\":20,\"differing\":2"));
    }

    #[test]
    fn retail_noise_hides_only_what_retail_shows() {
        let a = trace();
        let mut a2 = a.clone();
        set(&mut a2, 7, "punch.yaw", -1.0);
        a2.items[0]
            .params
            .insert("pitch".to_string(), Value::Num(110.0));
        let mut b = a.clone();
        set(&mut b, 7, "punch.yaw", 0.0);
        b.items[0]
            .params
            .insert("pitch".to_string(), Value::Num(105.0));
        let r = compare(&a, &b, &[&a2]);
        assert_eq!(row(&r, "punch.yaw").noise, Some(2.0));
        assert_eq!(r.differences(), 0, "{}", format(&r));
        // Outside the retail range it is a difference again, noisy or not.
        set(&mut b, 7, "punch.yaw", 5.0);
        b.items[0]
            .params
            .insert("pitch".to_string(), Value::Num(200.0));
        let r = compare(&a, &b, &[&a2]);
        assert_eq!(row(&r, "punch.yaw").differing, 1);
        assert_eq!(r.differences(), 2);
    }

    #[test]
    fn a_random_kick_direction_is_not_a_difference() {
        let a = trace();
        let mut a2 = a.clone();
        set(&mut a2, 7, "punch.yaw", -1.0);
        let mut b = a.clone();
        set(&mut b, 9, "punch.yaw", -1.0);
        assert_eq!(row(&compare(&a, &b, &[&a2]), "punch.yaw").differing, 0);
        // Without retail showing it is random, the sign counts.
        assert_eq!(row(&compare(&a, &b, &[&a]), "punch.yaw").differing, 1);
    }

    #[test]
    fn empty_input_is_not_checked() {
        let r = compare(&Trace::default(), &Trace::default(), &[]);
        assert_eq!(r.common, 0);
        assert_eq!(r.exit_code(), 2);
        assert!(r.not_checked.iter().any(|s| s.starts_with("clip:")));
        assert!(format(&r).contains("NOT CHECKED"));
        // One side empty is not a pass either.
        assert_eq!(compare(&trace(), &Trace::default(), &[]).exit_code(), 2);
    }

    #[test]
    fn a_field_absent_on_one_side_differs() {
        let a = trace();
        let mut b = a.clone();
        b.samples.get_mut(&3).unwrap().remove("clip");
        let r = compare(&a, &b, &[]);
        assert_eq!(row(&r, "clip").differing, 1);
        assert_eq!(row(&r, "clip").example.as_ref().unwrap().1, "absent");
    }

    #[test]
    fn unmet_expectations_are_named() {
        let mut t = trace();
        t.start = t.samples[&0].clone();
        let expect = [Expect::Weapon(28), Expect::Damage];
        assert_eq!(unmet(&t, &expect).len(), 2);
        set(&mut t, 4, "weapon_id", 28.0);
        set(&mut t, 4, "health", 0.5);
        assert!(unmet(&t, &expect).is_empty());
    }

    #[test]
    fn a_different_start_is_reported() {
        let mut a = Trace::default();
        let mut b = Trace::default();
        for (name, x, y) in [
            ("origin.x", 1.0, 4.0),
            ("origin.y", 0.0, 4.0),
            ("origin.z", 2.0, 2.0),
        ] {
            a.start.insert(name.to_string(), Value::Num(x));
            b.start.insert(name.to_string(), Value::Num(y));
        }
        let report = compare(&a, &b, &[]);
        assert_eq!(report.start_offset, Some(5.0));
        assert!(format(&report).contains("start positions 5.000 units apart"));
        assert_eq!(compare(&a, &Trace::default(), &[]).start_offset, None);
    }

    #[test]
    fn a_periodic_message_cut_off_by_the_end_of_a_capture_is_not_missing() {
        let msg = |cmd| item(cmd, "msg", "Account self", 0.0);
        let (mut a, mut b) = (Trace::default(), Trace::default());
        a.items = vec![msg(10), msg(100), msg(200)];
        b.items = vec![msg(12), msg(130)];
        let row = |a: &Trace, b: &Trace| {
            let report = compare(a, b, &[]);
            let row = report.lists.iter().find(|l| l.key == "Account self");
            row.map(|l| (l.missing, l.extra, l.late)).expect("a row")
        };
        assert_eq!(row(&a, &b), (0, 0, 0));
        // Two short is more than the phase explains.
        b.items.truncate(1);
        assert_eq!(row(&a, &b).0, 2);
    }
}
