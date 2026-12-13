//! The note beside a lost request used to say that the request is sent again, which is not
//! always so. The files of runs from before that still say it.
#![allow(dead_code)]

const BEFORE: &str =
    "Sent before the holder was killed; the reply was lost, so the request is sent again.";
pub const NOTE: &str = "Sent before the holder was killed, so the reply was lost.";

/// A recording that holds the old note, with the note of today.
pub fn note(recorded: &str) -> String {
    assert!(recorded.contains(BEFORE), "the recording has no old note");
    recorded.replace(BEFORE, NOTE)
}
