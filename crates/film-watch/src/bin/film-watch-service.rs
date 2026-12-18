//! The windowless watcher started at logon by `film-watch install`.
#![windows_subsystem = "windows"]

fn main() -> std::process::ExitCode {
    film_watch::run_service()
}
