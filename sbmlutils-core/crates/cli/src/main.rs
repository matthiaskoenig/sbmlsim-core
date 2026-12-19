//! One JSON request on stdin, one response on stdout.
use sbmlutils_core::{MAX_INPUT, run_with_status};
use std::io::{self, Read, Write};
use std::process::ExitCode;

fn main() -> io::Result<ExitCode> {
    if std::env::args_os().len() > 1 {
        eprintln!("Usage: sbmlutils < request.json > response.json");
        return Ok(ExitCode::from(2));
    }
    let mut input = Vec::new();
    io::stdin()
        .lock()
        .take(MAX_INPUT as u64 + 1)
        .read_to_end(&mut input)?;
    let (output, success) = run_with_status(&input);
    let mut stdout = io::stdout().lock();
    stdout.write_all(&output)?;
    stdout.write_all(b"\n")?;
    Ok(if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
