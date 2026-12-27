//! Programs of `tests/python` print the same here as in real Python, whose output is stored beside
//! them by `make.py`. `differences.txt` lists what is other on purpose, and why.
//!
//! `PYTHON_OUT=folder` keeps what the programs print here, `PYTHON_ONLY=word` runs only some.

use std::path::{Path, PathBuf};

use cs_mod_py::{parser::parse_source, vm::PyVm};

/// What a program prints, and its error if it ends with one.
fn run(name: &str, source: &str) -> String {
    run_with(name, source, 10_000_000).0
}

/// The same with so many steps at the most; and how many it took.
fn run_with(name: &str, source: &str, fuel: u64) -> (String, u64) {
    let program = match parse_source(name, source) {
        Ok(program) => program,
        Err(error) => return (format!("{error}\n"), 0),
    };
    let mut vm = PyVm::new("program", name, 4 << 20).expect("a VM");
    let result = vm.exec_program(&program, fuel, None);
    let mut out: String = vm
        .pending_logs
        .iter()
        .map(|line| format!("{line}\n"))
        .collect();
    if let Err(error) = result {
        out.push_str(&error.format_traceback());
        out.push('\n');
    }
    (out, vm.fuel_used())
}

fn programs(folder: &Path, all: &mut Vec<PathBuf>) {
    let mut inside: Vec<PathBuf> = std::fs::read_dir(folder)
        .expect("the folder")
        .map(|e| e.expect("an entry").path())
        .collect();
    inside.sort();
    for path in inside {
        if path.is_dir() {
            programs(&path, all);
        } else if path.extension().is_some_and(|e| e == "py") && !path.ends_with("make.py") {
            all.push(path);
        }
    }
}

fn text(path: &Path) -> String {
    let text = std::fs::read_to_string(path);
    text.unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n")
}

/// Whether two lines are the same but for the last digit of numbers such as `math.sin(2)`. These come
/// from the C library of the system, in real Python too, and the expected texts are from Windows.
fn same_but_for_last_digits(here: &str, there: &str) -> bool {
    let end = |c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c));
    let (mut a, mut b) = (here.split_inclusive(end), there.split_inclusive(end));
    loop {
        let (a, b) = match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) if a == b => continue,
            (Some(a), Some(b)) => (a, b),
            _ => return false,
        };
        let (x, y) = (a.trim_end_matches(end), b.trim_end_matches(end));
        let near = x.contains('.')
            && a[x.len()..] == b[y.len()..]
            && matches!((x.parse::<f64>(), y.parse::<f64>()),
                (Ok(x), Ok(y)) if (x - y).abs() <= 4.0 * f64::EPSILON * x.abs());
        if !near {
            return false;
        }
    }
}

#[test]
fn only_a_last_digit_may_differ() {
    let fits = same_but_for_last_digits;
    assert!(fits(
        "a ¦ 0.7470222972386603, 1",
        "a ¦ 0.7470222972386602, 1"
    ));
    assert!(fits("(-1.2451734357184063)", "(-1.2451734357184066)"));
    assert!(!fits("0.7470222972386603", "0.747022297238661"));
    assert!(!fits("0.7470222972386603 a", "0.7470222972386602 b"));
    assert!(!fits("12345678901234567", "12345678901234568"));
    assert!(!fits("0.5", "0.5, 0.5"));
    assert!(!fits("nan", "0.5"));
}

#[test]
fn programs_print_what_real_python_prints() {
    let fits = |a: &str, b: &str| a == b || !cfg!(windows) && same_but_for_last_digits(a, b);
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python");
    let mut all = Vec::new();
    programs(&folder, &mut all);
    let only = std::env::var("PYTHON_ONLY").unwrap_or_default();
    let keep = std::env::var_os("PYTHON_OUT").map(PathBuf::from);
    let (mut same, mut wrong) = (0, Vec::new());
    for path in all {
        let name = path
            .strip_prefix(&folder)
            .expect("in the folder")
            .to_string_lossy()
            .replace('\\', "/");
        if !name.contains(&only) {
            continue;
        }
        let here = run(&name, &text(&path));
        if let Some(keep) = &keep {
            let file = keep.join(name.replace('/', "-").replace(".py", ".txt"));
            std::fs::write(file, &here).expect("written");
        }
        let there = text(&path.with_extension("txt"));
        if fits(&here, &there) {
            same += 1;
            continue;
        }
        let line = here
            .lines()
            .zip(there.lines())
            .position(|(a, b)| !fits(a, b));
        let line = line.unwrap_or_else(|| here.lines().count().min(there.lines().count()));
        wrong.push(format!(
            "{name}, line {} of what it prints:\n  here:   {}\n  Python: {}",
            line + 1,
            here.lines().nth(line).unwrap_or("(nothing)"),
            there.lines().nth(line).unwrap_or("(nothing)"),
        ));
    }
    println!("{same} programs print the same, {} do not", wrong.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(same > 0, "no program ran");
}

/// For trying things: `PYTHON_FILE=file cargo test ... one_program -- --ignored --nocapture`.
/// `PYTHON_FUEL` is the most steps.
#[test]
#[ignore = "a tool: it runs the program that PYTHON_FILE names"]
fn one_program() {
    let path = PathBuf::from(std::env::var_os("PYTHON_FILE").expect("PYTHON_FILE"));
    let fuel = std::env::var("PYTHON_FUEL").map_or(10_000_000, |n| n.parse().expect("a number"));
    let name = path.file_name().expect("a name").to_string_lossy();
    let start = std::time::Instant::now();
    let (out, used) = run_with(&name, &text(&path), fuel);
    println!("=====\n{out}=====END\n{used} steps, {:?}", start.elapsed());
}
