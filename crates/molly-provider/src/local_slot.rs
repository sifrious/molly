use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(3600);
const PROBE: Duration = Duration::from_millis(50);
const MAX_SLOTS: usize = 8;

/// Hold the optional cross-process model slot until the response has been read.
/// The slot is a separate SQLite file: it never locks task or evidence writes.
/// Dropping the connection (including on process exit) releases the transaction.
///
/// `MOLLY_LOCAL_MODEL_SLOTS` sets how many requests may hold a slot at once. It
/// defaults to 1, which locks the `MOLLY_LOCAL_MODEL_SLOT` file itself. A value
/// from 2 to 8 locks any free file among `<slot>.slot-0` to `<slot>.slot-(N-1)`.
///
/// # Errors
///
/// The slot count is not a number from 1 to 8, or the configured slot cannot be
/// opened or acquired within one hour.
pub fn local_model_slot() -> rusqlite::Result<Option<rusqlite::Connection>> {
    let Some(path) = std::env::var_os("MOLLY_LOCAL_MODEL_SLOT") else {
        return Ok(None);
    };
    let slots = slot_count(std::env::var_os("MOLLY_LOCAL_MODEL_SLOTS"))?;
    acquire(Path::new(&path), slots, WAIT).map(Some)
}

fn slot_count(value: Option<OsString>) -> rusqlite::Result<usize> {
    let Some(value) = value else {
        return Ok(1);
    };
    value
        .to_str()
        .and_then(|text| text.parse::<usize>().ok())
        .filter(|slots| (1..=MAX_SLOTS).contains(slots))
        .ok_or_else(|| {
            rusqlite::Error::ToSqlConversionFailure(
                "MOLLY_LOCAL_MODEL_SLOTS must be a number from 1 to 8".into(),
            )
        })
}

fn acquire(base: &Path, slots: usize, wait: Duration) -> rusqlite::Result<rusqlite::Connection> {
    if slots == 1 {
        let slot = rusqlite::Connection::open(base)?;
        slot.busy_timeout(wait)?;
        slot.execute_batch("BEGIN IMMEDIATE")?;
        return Ok(slot);
    }
    let mut candidates = Vec::with_capacity(slots);
    for index in 0..slots {
        let mut path = base.as_os_str().to_owned();
        path.push(format!(".slot-{index}"));
        let slot = rusqlite::Connection::open(path)?;
        slot.busy_timeout(PROBE)?;
        candidates.push(slot);
    }
    let deadline = Instant::now() + wait;
    loop {
        let mut busy = None;
        for index in 0..candidates.len() {
            match candidates[index].execute_batch("BEGIN IMMEDIATE") {
                Ok(()) => return Ok(candidates.swap_remove(index)),
                Err(error) if is_busy(&error) => busy = Some(error),
                Err(error) => return Err(error),
            }
        }
        if let Some(error) = busy.filter(|_| Instant::now() >= deadline) {
            return Err(error);
        }
    }
}

fn is_busy(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::mpsc;

    const SHORT: Duration = Duration::from_millis(200);
    const LONG: Duration = Duration::from_secs(30);

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("molly-slot-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn base(&self) -> PathBuf {
            self.0.join("model.sqlite")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn waiter(base: PathBuf, slots: usize) -> mpsc::Receiver<rusqlite::Connection> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(acquire(&base, slots, LONG).unwrap());
        });
        receiver
    }

    #[test]
    fn slot_count_defaults_to_one_and_rejects_values_outside_one_to_eight() {
        assert_eq!(slot_count(None).unwrap(), 1);
        assert_eq!(slot_count(Some("1".into())).unwrap(), 1);
        assert_eq!(slot_count(Some("8".into())).unwrap(), 8);
        for invalid in ["0", "9", "", "two", "-1", " 2"] {
            assert!(slot_count(Some(invalid.into())).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn one_slot_serializes_holders_on_the_configured_file() {
        let scratch = Scratch::new("one");
        let first = acquire(&scratch.base(), 1, SHORT).unwrap();
        assert!(scratch.base().exists());
        assert!(!scratch.0.join("model.sqlite.slot-0").exists());
        assert!(is_busy(&acquire(&scratch.base(), 1, SHORT).unwrap_err()));

        let second = waiter(scratch.base(), 1);
        assert!(second.recv_timeout(SHORT).is_err());
        drop(first);
        second.recv_timeout(LONG).unwrap();
    }

    #[test]
    fn two_slots_admit_two_holders_and_block_a_third_until_one_drops() {
        let scratch = Scratch::new("two");
        let first = acquire(&scratch.base(), 2, SHORT).unwrap();
        let second = acquire(&scratch.base(), 2, SHORT).unwrap();
        assert!(!scratch.base().exists());
        assert!(scratch.0.join("model.sqlite.slot-0").exists());
        assert!(scratch.0.join("model.sqlite.slot-1").exists());
        assert!(is_busy(&acquire(&scratch.base(), 2, SHORT).unwrap_err()));

        let third = waiter(scratch.base(), 2);
        assert!(third.recv_timeout(SHORT * 2).is_err());
        drop(second);
        let third = third.recv_timeout(LONG).unwrap();
        assert!(is_busy(&acquire(&scratch.base(), 2, SHORT).unwrap_err()));
        drop((first, third));
    }
}
