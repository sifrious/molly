//! Owner-workspace intake for a pre-push rejection and for sending a held candidate
//! back for one fresh attempt. Same-UID processes are inside this boundary: neither
//! a human approval nor a sandbox for privileged Git/SQLite.
use super::apply;
use super::core::{Request, Result, ReviewHoldReceipt, ReviewSendBackReceipt};
use rusqlite::{Connection, FileControl, OpenFlags};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::Command;

#[cfg(target_os = "macos")]
const NOFOLLOW: i32 = 0x0100;
#[cfg(target_os = "linux")]
const NOFOLLOW: i32 = 0o400000;
const MAX_RECEIPT: u64 = 8192;

fn owner_uid() -> Result<u32> {
    let output = Command::new("/usr/bin/id").arg("-u").env_clear().output()?;
    if !output.status.success() {
        return Err("cannot determine the workspace owner UID".into());
    }
    Ok(std::str::from_utf8(&output.stdout)?.trim().parse()?)
}

fn same_file(before: &Metadata, after: &Metadata) -> bool {
    before.dev() == after.dev() && before.ino() == after.ino()
}

fn validate_file(metadata: &Metadata, owner: u32) -> Result<()> {
    if !metadata.is_file()
        || metadata.uid() != owner
        || metadata.mode() & 0o7777 != 0o600
        || metadata.nlink() != 1
    {
        return Err("private review requires owner-only single-link regular files".into());
    }
    Ok(())
}

fn validate_dir(metadata: &Metadata, owner: u32) -> Result<()> {
    if !metadata.is_dir() || metadata.uid() != owner || metadata.mode() & 0o7777 != 0o700 {
        return Err("private review requires an owner-only workspace directory".into());
    }
    Ok(())
}

fn checked_file(path: &Path, owner: u32) -> Result<File> {
    let expected = fs::symlink_metadata(path)?;
    validate_file(&expected, owner)?;
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(NOFOLLOW)
        .open(path)?;
    let opened = f.metadata()?;
    validate_file(&opened, owner)?;
    if !same_file(&expected, &opened) {
        return Err("private review file identity changed".into());
    }
    Ok(f)
}

fn verify_identity(root: &Path, dir: &File, database: &Path, db: &File, owner: u32) -> Result<()> {
    let current_dir = fs::symlink_metadata(root)?;
    let current_db = fs::symlink_metadata(database)?;
    validate_dir(&current_dir, owner)?;
    validate_file(&current_db, owner)?;
    if !same_file(&dir.metadata()?, &current_dir) || !same_file(&db.metadata()?, &current_db) {
        return Err("private review workspace identity changed".into());
    }
    for suffix in [
        "pipeline.sqlite-journal",
        "pipeline.sqlite-wal",
        "pipeline.sqlite-shm",
    ] {
        match fs::symlink_metadata(root.join(suffix)) {
            Ok(found) => validate_file(&found, owner)?,
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(super) fn run(root: &str) -> Result<(String, u8)> {
    intake(root, "review-hold.json", |bytes| {
        let receipt: ReviewHoldReceipt = serde_json::from_slice(bytes)?;
        if receipt.schema != "molly.pipeline-review-hold.v1" {
            return Err("unsupported private review receipt version".into());
        }
        Ok(Request::private_review_hold(receipt))
    })
}

pub(super) fn run_send_back(root: &str) -> Result<(String, u8)> {
    intake(root, "review-send-back.json", |bytes| {
        let receipt: ReviewSendBackReceipt = serde_json::from_slice(bytes)?;
        if receipt.schema != "molly.pipeline-review-send-back.v1" {
            return Err("unsupported private review receipt version".into());
        }
        Ok(Request::private_review_send_back(receipt))
    })
}

fn intake(
    root: &str,
    receipt_name: &str,
    parse: impl FnOnce(&[u8]) -> Result<Request>,
) -> Result<(String, u8)> {
    // A trailing slash or dot component can cause lstat to follow the
    // user-supplied root link rather than inspect it.
    let root_name = root.trim_end_matches('/');
    if root_name.is_empty() || root_name.split('/').any(|part| part == "." || part == "..") {
        return Err("invalid private review workspace path".into());
    }
    let supplied = Path::new(root_name);
    let owner = owner_uid()?;
    let original = fs::symlink_metadata(supplied)?;
    validate_dir(&original, owner)?;
    let root = supplied.canonicalize()?;
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(NOFOLLOW)
        .open(&root)?;
    if !same_file(&original, &dir.metadata()?) {
        return Err("private review workspace identity changed".into());
    }

    // The receipt conveys owner-workspace assertions about digests. It does not
    // independently verify the artifact bytes or authorize a push.
    let mut bytes = Vec::new();
    checked_file(&root.join(receipt_name), owner)?
        .take(MAX_RECEIPT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_RECEIPT {
        return Err("private review receipt too large".into());
    }
    let request = parse(&bytes)?;

    let database = root.join("pipeline.sqlite");
    let db = checked_file(&database, owner)?;
    verify_identity(&root, &dir, &database, &db, owner)?;
    let mut conn = Connection::open_with_flags(
        &database,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    let guard = |connection: &Connection| -> Result<()> {
        verify_identity(&root, &dir, &database, &db, owner)?;
        let mut moved = 0;
        connection.file_control(Some("main"), FileControl::HasMoved(&mut moved))?;
        if moved != 0 {
            return Err("private review database identity changed".into());
        }
        Ok(())
    };
    let outcome = apply(&mut conn, &request, guard)?;
    Ok((format!("{}\n", serde_json::to_string(&outcome)?), 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, symlink};

    #[test]
    fn root_and_database_aliases_cannot_enter_owner_review() {
        let outer = molly_verify::scratch_dir("pipeline-review-boundary");
        fs::DirBuilder::new().mode(0o700).create(&outer).unwrap();
        let result = (|| -> Result<()> {
            let root = outer.join("root");
            fs::DirBuilder::new().mode(0o700).create(&root)?;
            let alias = outer.join("alias");
            symlink(&root, &alias)?;
            for supplied in [
                alias.display().to_string(),
                format!("{}/", alias.display()),
                format!("{}/.", alias.display()),
            ] {
                assert!(
                    run(&supplied)
                        .unwrap_err()
                        .to_string()
                        .contains("workspace")
                );
            }

            let owned = outer.join("owned.sqlite");
            File::create(&owned)?;
            let db_path = root.join("pipeline.sqlite");
            symlink(&owned, &db_path)?;
            let uid = owner_uid()?;
            assert!(checked_file(&db_path, uid).is_err());
            fs::remove_file(&db_path)?;
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&db_path)?;
            let dir = File::open(&root)?;
            let db = checked_file(&db_path, uid)?;
            verify_identity(&root, &dir, &db_path, &db, uid)?;
            let sidecar = root.join("pipeline.sqlite-wal");
            symlink(&owned, &sidecar)?;
            assert!(verify_identity(&root, &dir, &db_path, &db, uid).is_err());
            fs::remove_file(&sidecar)?;
            fs::rename(&db_path, root.join("original.sqlite"))?;
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&db_path)?;
            assert!(verify_identity(&root, &dir, &db_path, &db, uid).is_err());
            Ok(())
        })();
        fs::remove_dir_all(outer).unwrap();
        result.unwrap();
    }
}
