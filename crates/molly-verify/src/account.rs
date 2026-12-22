//! The home folder of the account this process runs as, from the user database.

use std::path::PathBuf;

/// The home directory of the account running this process, read from the user database
/// (`dscl` on macOS, `getent` elsewhere), so neither `$HOME` nor any variable an agent sets can
/// move it. `None` when the database cannot be read. The gate takes its folder from it, and the
/// verifier applies the programs-only rule of `verifier.path_dirs` under it.
#[must_use]
pub fn account_home() -> Option<PathBuf> {
    let user = std::process::Command::new("/usr/bin/id")
        .arg("-un")
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|user| !user.is_empty())?;
    if cfg!(target_os = "macos") {
        let output = std::process::Command::new("/usr/bin/dscl")
            .args([".", "-read", &format!("/Users/{user}"), "NFSHomeDirectory"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let home = text.split_once(':')?.1.trim();
        (!home.is_empty()).then(|| PathBuf::from(home))
    } else {
        let output = std::process::Command::new("getent")
            .args(["passwd", &user])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let home = text.trim().split(':').nth(5)?;
        (!home.is_empty()).then(|| PathBuf::from(home))
    }
}
