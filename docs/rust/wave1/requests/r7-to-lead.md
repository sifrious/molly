# R7 request: make `pack` public (crates/molly-run/src/lib.rs)

File: `crates/molly-run/src/lib.rs`

```diff
-mod pack;
+pub mod pack;
```

Why: `pack::tier_zero` (the tier-zero patch step) is public inside a private module, so nothing outside the crate can call it, and clippy flags it as dead code (R7 carries an `#[allow(dead_code)]` on `pub mod tier_zero;` in `pack.rs`, to be deleted when this lands). The existing `pub use pack::{PackItem, retrieve};` stays valid.

Also: the repository's pre-commit gate needs `~/.config/molly/linear-scrub.json` (or `MOLLY_SCRUB_MAP` pointing at a file that holds `{}` on purpose). It is missing on this machine, so R7 could not commit.
