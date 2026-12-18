//! Where subtitles are read from and written to (spec 002 R5, R6, D4).

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use thiserror::Error;

/// Suffix appended to the input name for the `--in-place` backup. Not
/// `.srt`, so Kodi does not list the backup as a subtitle.
pub const BACKUP_SUFFIX: &str = ".subkit-backup";

/// Where a subtitle is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// Standard input (`-` on the command line).
    Stdin,
    /// A file.
    File(PathBuf),
}

impl Input {
    /// Read `-` as standard input and anything else as a path.
    pub fn from_argument(argument: &Path) -> Self {
        if argument == Path::new("-") {
            Self::Stdin
        } else {
            Self::File(argument.to_path_buf())
        }
    }

    /// Return the name to show in messages.
    pub fn display_name(&self) -> String {
        match self {
            Self::Stdin => "<stdin>".to_owned(),
            Self::File(path) => path.display().to_string(),
        }
    }

    /// Read all the bytes.
    ///
    /// # Errors
    ///
    /// The I/O error of the read.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        match self {
            Self::Stdin => {
                let mut bytes = Vec::new();
                io::stdin().lock().read_to_end(&mut bytes)?;
                Ok(bytes)
            }
            Self::File(path) => fs::read(path),
        }
    }
}

/// Where a fixed subtitle is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// Standard output (the default).
    Stdout,
    /// Another file (`-o FILE`), replaced atomically.
    File(PathBuf),
    /// Over the input file (`--in-place`), after saving a backup.
    InPlace,
}

/// Why a subtitle could not be written.
#[derive(Debug, Error)]
pub enum OutputError {
    /// `--in-place` with standard input.
    #[error("--in-place needs a file, not standard input")]
    InPlaceStdin,
    /// The backup file is already there.
    #[error("backup {} already exists; move it away first", .0.display())]
    BackupExists(PathBuf),
    /// Any I/O failure.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file concerned.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> OutputError + '_ {
    move |source| OutputError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Return the backup path of an input file: `name.srt.subkit-backup`.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(BACKUP_SUFFIX);
    PathBuf::from(name)
}

/// Write `content` to `target` through a temporary file in the same folder,
/// renamed over the target, so a failure never leaves a half-written file.
fn write_atomically(target: &Path, content: &[u8]) -> Result<(), OutputError> {
    let folder = match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let mut temporary = tempfile::NamedTempFile::new_in(folder).map_err(io_error(target))?;
    temporary.write_all(content).map_err(io_error(target))?;
    temporary
        .persist(target)
        .map_err(|error| io_error(target)(error.error))?;
    Ok(())
}

/// Copy `path` to its backup, refusing to replace an existing backup.
///
/// `create_new` makes "the backup does not exist yet" and "create it" one
/// atomic step, so a backup appearing in between is never overwritten.
fn save_backup(path: &Path) -> Result<(), OutputError> {
    let backup = backup_path(path);
    let mut target = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            return Err(OutputError::BackupExists(backup));
        }
        Err(error) => return Err(io_error(&backup)(error)),
    };
    let mut source = fs::File::open(path).map_err(io_error(path))?;
    io::copy(&mut source, &mut target).map_err(io_error(&backup))?;
    Ok(())
}

/// Write the fixed subtitle.
///
/// # Errors
///
/// [`OutputError::InPlaceStdin`] for `--in-place` on standard input,
/// [`OutputError::BackupExists`] when the backup would overwrite a file,
/// [`OutputError::Io`] for any write failure.
pub fn write(destination: &Destination, input: &Input, content: &str) -> Result<(), OutputError> {
    match destination {
        Destination::Stdout => {
            let mut stdout = io::stdout().lock();
            stdout
                .write_all(content.as_bytes())
                .and_then(|()| stdout.flush())
                .map_err(io_error(Path::new("<stdout>")))
        }
        Destination::File(path) => write_atomically(path, content.as_bytes()),
        Destination::InPlace => {
            let Input::File(path) = input else {
                return Err(OutputError::InPlaceStdin);
            };
            save_backup(path)?;
            write_atomically(path, content.as_bytes())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_dash_as_stdin() {
        assert_eq!(Input::from_argument(Path::new("-")), Input::Stdin);
        assert_eq!(
            Input::from_argument(Path::new("a.srt")),
            Input::File("a.srt".into())
        );
    }

    #[test]
    fn writes_another_file() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("out.srt");
        write(&Destination::File(target.clone()), &Input::Stdin, "texte").unwrap();
        assert_eq!(fs::read_to_string(target).unwrap(), "texte");
    }

    #[test]
    fn in_place_keeps_a_backup_and_never_overwrites_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("film.fr.srt");
        fs::write(&path, "avant").unwrap();
        let input = Input::File(path.clone());
        write(&Destination::InPlace, &input, "après").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "après");
        let backup = folder.path().join("film.fr.srt.subkit-backup");
        assert_eq!(fs::read_to_string(&backup).unwrap(), "avant");
        let refused = write(&Destination::InPlace, &input, "encore");
        assert!(matches!(refused, Err(OutputError::BackupExists(_))));
        assert_eq!(fs::read_to_string(&path).unwrap(), "après");
    }

    #[test]
    fn in_place_refuses_stdin() {
        assert!(matches!(
            write(&Destination::InPlace, &Input::Stdin, "x"),
            Err(OutputError::InPlaceStdin)
        ));
    }
}
