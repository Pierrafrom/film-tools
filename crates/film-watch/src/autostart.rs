//! Starting the watcher at logon (spec 003 R14, D4): a value under the
//! user's `Run` registry key, which needs no administrator rights.

use std::io;
use std::process::Command;

use thiserror::Error;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "film-watch";
const VALUE_TYPE: &str = "REG_SZ";

/// Why the logon entry could not be changed.
#[derive(Debug, Error)]
pub enum AutostartError {
    /// `reg.exe` could not be started.
    #[error("cannot run reg.exe: {0}")]
    Io(#[from] io::Error),
    /// Autostart uses the Windows registry.
    #[error("install and uninstall need Windows")]
    Unsupported,
    /// `reg.exe` refused the change.
    #[error("reg.exe failed: {0}")]
    Refused(String),
}

fn reg(arguments: &[&str]) -> Result<std::process::Output, AutostartError> {
    if !cfg!(windows) {
        return Err(AutostartError::Unsupported);
    }
    Ok(Command::new("reg").args(arguments).output()?)
}

/// Quote one argument of a Windows command line, following the
/// `CommandLineToArgvW` rules: backslashes are literal except before a
/// quote, where they are doubled, and inner quotes are escaped.
pub fn quote(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.to_owned();
    }
    let mut quoted = String::from('"');
    let mut backslashes = 0;
    for character in argument.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(backslashes + 1));
                backslashes = 0;
            }
            _ => backslashes = 0,
        }
        quoted.push(character);
    }
    quoted.push_str(&"\\".repeat(backslashes));
    quoted.push('"');
    quoted
}

/// Join arguments into one Windows command line, quoting as needed.
pub fn join_arguments(arguments: &[String]) -> String {
    arguments
        .iter()
        .map(|argument| quote(argument))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Join a program and its arguments into one Windows command line.
pub fn command_line(program: &str, arguments: &[String]) -> String {
    format!("{} {}", quote(program), join_arguments(arguments))
}

/// Register `command` to run at every logon, replacing any earlier one.
///
/// # Errors
///
/// [`AutostartError`] when the registry cannot be written.
pub fn install(command: &str) -> Result<(), AutostartError> {
    let output = reg(&[
        "add", RUN_KEY, "/v", VALUE_NAME, "/t", VALUE_TYPE, "/d", command, "/f",
    ])?;
    if output.status.success() {
        Ok(())
    } else {
        Err(AutostartError::Refused(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

/// Remove the logon entry; `false` if there was none.
///
/// # Errors
///
/// [`AutostartError::Io`] when `reg.exe` cannot run.
pub fn uninstall() -> Result<bool, AutostartError> {
    Ok(reg(&["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])?
        .status
        .success())
}

/// Return the registered command, if any.
///
/// # Errors
///
/// [`AutostartError::Io`] when `reg.exe` cannot run.
pub fn query() -> Result<Option<String>, AutostartError> {
    let output = match reg(&["query", RUN_KEY, "/v", VALUE_NAME]) {
        Err(AutostartError::Unsupported) => return Ok(None),
        result => result?,
    };
    if !output.status.success() {
        return Ok(None);
    }
    Ok(parse_query(&String::from_utf8_lossy(&output.stdout)))
}

/// Extract the value from `reg query` output (`    name    REG_SZ    data`).
fn parse_query(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let (_, data) = line.split_once(VALUE_TYPE)?;
        Some(data.trim().to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_arguments_with_spaces() {
        let arguments = vec![
            "--library".to_owned(),
            r"C:\My Films".to_owned(),
            "--dry-run".to_owned(),
        ];
        assert_eq!(
            command_line(r"C:\bin\film-watch-service.exe", &arguments),
            r#"C:\bin\film-watch-service.exe --library "C:\My Films" --dry-run"#
        );
        assert_eq!(quote(""), r#""""#);
        assert_eq!(quote(r"C:\My Films\"), r#""C:\My Films\\""#);
        assert_eq!(quote(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quote(r#"a\"b"#), r#""a\\\"b""#);
    }

    #[test]
    fn reads_the_value_from_reg_query_output() {
        let output = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\r\n    \
                      film-watch    REG_SZ    C:\\bin\\film-watch-service.exe --library C:\\Films\r\n\r\n";
        assert_eq!(
            parse_query(output).as_deref(),
            Some(r"C:\bin\film-watch-service.exe --library C:\Films")
        );
        assert_eq!(parse_query("nothing"), None);
    }
}
