//! `subkit`: check and fix SRT subtitles. All logic lives in the library;
//! see [`subkit::run`].

fn main() -> std::process::ExitCode {
    subkit::run()
}
