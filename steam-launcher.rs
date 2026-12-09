// Play-Test.exe: starts Play-Test.cmd beside it, for Steam's "Add a Non-Steam Game", which lists .exe files only.
// Build.cmd builds it into the larp folder.
use std::process::{Command, exit};

fn main() {
    let script = std::env::current_exe().expect("own path").with_file_name("Play-Test.cmd");
    match Command::new(&script).args(std::env::args_os().skip(1)).status() {
        Ok(status) => exit(status.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("Could not start {}: {e}", script.display());
            exit(1)
        }
    }
}
