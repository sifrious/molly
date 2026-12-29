# Historical fresh install proof for MME-9313

[`scripts/acceptance/fresh-consumer.sh`](../../../../../scripts/acceptance/fresh-consumer.sh) packaged commit `d7beac9d`, installed it into new Laravel 12.78.0 and 13.49.0 applications on macOS (arm64, PHP 8.4.23, Composer 2.11.2), and wrote these files. It ran with a `molly-core` built from the same commit:

```bash
cargo build --locked -p molly-core
MOLLY_CORE="$PWD/target/debug/molly-core" scripts/acceptance/fresh-consumer.sh
```

These results describe commit `d7beac9d`; the consolidation does not rerun the fresh application installs.

The script exited 1, because one check failed in both applications. The evidence was recorded at commit `d7beac9d`. The later commits add these evidence files and change one comment in `rust-toolchain.toml`, with channel and components unchanged.

| Result | What it covers |
| --- | --- |
| PASS | The package holds no root `Cargo.toml`, `Cargo.lock`, `crates/` or `target/`, so not the Rust core. It does ship two other Rust files, `contracts/wave0/rust/provider.rs` and `rust-toolchain.toml`. Composer installs it, the config publishes and the database migrates with no `molly-core` binary. |
| PASS | With `MOLLY_RUST_CORE` unset the Rust core is off. With a missing binary, PHP counts and reports `rust_core_binary_missing`. With the binary, Rust line counts equal PHP line counts for three samples. |
| PASS | `molly:demo` saves the task and its protected test fails its assertion before any change. |
| FAIL | `molly-core bloom-contract` refuses a new Laravel application with `REDACTION_UNSUPPORTED`, because its `.env` uses `"${APP_NAME}"`. `php artisan molly:bloom-contract` accepts the same application. |
| PASS | With the two `${...}` lines removed from `.env`, PHP and `molly-core` wrote the same contract bytes. |
| NOT_RUN | `molly:start`, which needs a local model. |

[`results.tsv`](results.tsv) has one line per check and [`versions.txt`](versions.txt) the digests. The JSON files have local paths replaced with `<work>` and `<repository>`, so the contract digests in `results.tsv`, taken before that replacement, do not match the digests of these copies.
