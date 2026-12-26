use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(cs_arena::report::main_with(std::env::args().skip(1)))
}
