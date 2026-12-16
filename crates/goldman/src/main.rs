use std::process::ExitCode;

fn main() -> ExitCode {
    goldman::cli::run(std::env::args_os(), &goldman::config::Env::from_process())
}
