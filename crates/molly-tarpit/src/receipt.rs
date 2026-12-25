//! Writing Tarpit documents: private files (0600 in a 0700 directory), replaced atomically, and
//! the SHA-256 of the bytes written, which `route.json` quotes as `receipt_sha256`.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use molly_complexity::structure::php_encode;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Write `text` to `path` with mode 0600, creating its directory with mode 0700.
pub fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no directory"))?;
    create_private_dir(directory)?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let temporary = directory.join(format!(
        ".{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    {
        // A leftover file (or a planted symlink) at the temporary path is removed, never followed.
        let _ = fs::remove_file(&temporary);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(&temporary, path)
}

/// Create `directory` with mode 0700, or check an existing one: it must be a real directory, not
/// a symlink, and one that is group or world writable is tightened to 0700 before anything is
/// written in it.
fn create_private_dir(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
        let metadata = fs::symlink_metadata(directory)?;
        if !metadata.file_type().is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the Tarpit directory is a symlink or not a directory",
            ));
        }
        if metadata.permissions().mode() & 0o022 != 0 {
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(directory)
    }
}

/// The document as written: pretty JSON with PHP's escaping and a trailing newline.
pub fn render(document: &Value) -> String {
    php_encode(document, true) + "\n"
}

/// Lower-case hex SHA-256 of `text`.
pub fn sha256(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

/// Write `document` to `path` and return the SHA-256 of the bytes written.
pub fn write(path: &Path, document: &Value) -> io::Result<String> {
    let text = render(document);
    write_private(path, &text)?;
    Ok(sha256(&text))
}
