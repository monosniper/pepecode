use std::process::ExitCode;

fn main() -> ExitCode {
    match pepe_ui::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pepe: {error}");

            ExitCode::FAILURE
        }
    }
}
