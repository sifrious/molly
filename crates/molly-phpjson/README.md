# molly-phpjson

`json_decode` and `json_encode` as PHP 8.4 runs them, for Rust. The bytes, the depth limits
and the `json_last_error()` codes match PHP, including the cases where PHP differs from
`serde_json`.

Use it when Rust code reads or writes JSON that PHP also reads or writes: a settings file
both sides edit, or a hash computed over encoded text. Use `serde_json` for everything else.

The crate has no dependencies and forbids `unsafe`.

## Usage

```toml
[dependencies]
molly-phpjson = "0.1"
```

```rust
use molly_phpjson::{Options, decode, encode};

// PHP: json_encode(json_decode($text, true, 512), JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)
let value = decode(r#"{"0":"a","1":1.0,"url":"a/b"}"#, 512)?;
let text = encode(&value, Options::default())?;
assert_eq!(text, r#"{"0":"a","1":1,"url":"a/b"}"#);
```

`decode(text, depth)` is `json_decode($text, true, $depth)`. `decode_with(text, DecodeOptions)`
adds `JSON_BIGINT_AS_STRING`. `encode(&value, Options)` is `json_encode`.

### Flags

`encode` always sets `JSON_UNESCAPED_SLASHES`. `Options` sets the rest:

| `Options` field | PHP flag | Default |
| --- | --- | --- |
| `escape_unicode: true` | leaves out `JSON_UNESCAPED_UNICODE` | off, so non-ASCII is printed as is |
| `preserve_zero_fraction` | `JSON_PRESERVE_ZERO_FRACTION` | off |
| `pretty_print` | `JSON_PRETTY_PRINT` | off |

`Options::php_flags()` returns the integer to give PHP for the same output, and
`Options::from_php_flags(i64)` is the inverse. It refuses a flag set that lacks
`JSON_UNESCAPED_SLASHES` or has any flag not listed above, such as `JSON_FORCE_OBJECT`.

`decode` always behaves as `$associative = true`, so `JSON_OBJECT_AS_ARRAY` is implied.
`JSON_INVALID_UTF8_IGNORE` and `JSON_INVALID_UTF8_SUBSTITUTE` do not apply because the input
is a `&str`. `JSON_THROW_ON_ERROR` is the `Result`.

### Error codes

`DecodeError::php_error_code()` and `EncodeError::php_error_code()` return an `ErrorCode`.
`ErrorCode::code()` is the `json_last_error()` integer, `message()` is the
`json_last_error_msg()` text, and `constant_name()` is the `JSON_ERROR_*` name.

`DecodeError::Syntax` covers three PHP codes. `decode_error_code(text, depth)` returns the
exact `json_last_error()` value for a text:

```rust
use molly_phpjson::{ErrorCode, decode_error_code};

assert_eq!(decode_error_code("[1}", 512), ErrorCode::StateMismatch);   // 2
assert_eq!(decode_error_code("\"a\tb\"", 512), ErrorCode::CtrlChar);   // 3
assert_eq!(decode_error_code("[1,]", 512), ErrorCode::Syntax);         // 4
```

| Constant | Code | This crate |
| --- | --- | --- |
| `JSON_ERROR_NONE` | 0 | yes |
| `JSON_ERROR_DEPTH` | 1 | yes, decode and encode |
| `JSON_ERROR_STATE_MISMATCH` | 2 | yes, decode only through `decode_error_code` |
| `JSON_ERROR_CTRL_CHAR` | 3 | yes, decode only through `decode_error_code` |
| `JSON_ERROR_SYNTAX` | 4 | yes |
| `JSON_ERROR_UTF8` | 5 | never: input is a `&str`, and `Value::Str` holds a `String` |
| `JSON_ERROR_RECURSION` | 6 | never: `Value` cannot hold a cycle |
| `JSON_ERROR_INF_OR_NAN` | 7 | yes, encode |
| `JSON_ERROR_UNSUPPORTED_TYPE` | 8 | never: `Value` has no resources |
| `JSON_ERROR_INVALID_PROPERTY_NAME` | 9 | never: objects always decode to arrays |
| `JSON_ERROR_UTF16` | 10 | yes, decode |
| `JSON_ERROR_NON_BACKED_ENUM` | 11 | never: `Value` has no enums |

A bad `$depth` argument (`DecodeError::BadDepth`, `DecodeError::DepthTooLarge`) is a
`ValueError` in PHP, and `json_last_error()` is 0 afterwards, so `php_error_code()` returns
`ErrorCode::None` for both.

## PHP compared with `serde_json`

Each row was run through PHP 8.4.23 (`json_decode($text, true)` then
`json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)`) and through
`serde_json` 1 (`from_str::<Value>` then `to_string`, default features). This crate prints
what PHP prints on every row.

| Input | PHP 8.4 | `serde_json` |
| --- | --- | --- |
| `1.0` | `1` (`1.0` with `JSON_PRESERVE_ZERO_FRACTION`) | `1.0` |
| `1e25` | `1.0e+25` | `1e+25` |
| `1e16` | `10000000000000000` | `1e+16` |
| `[1.5e-5]` | `[1.5e-5]` | `[0.000015]` |
| `5e-324` | `5.0e-324` | `5e-324` |
| `-0` | `0` | `-0.0` |
| `-0.0` | `-0` | `-0.0` |
| `9223372036854775808` | float, `9.223372036854776e+18` | integer, `9223372036854775808` (a `u64`) |
| `123456789012345678901234567890` | float, `1.2345678901234568e+29` | float, `1.2345678901234568e+29` |
| `{"0":"a"}` | list, `["a"]` | object, `{"0":"a"}` |
| `{"b":1,"a":2}` | `{"b":1,"a":2}` (insertion order) | `{"a":2,"b":1}` (sorted, unless `preserve_order`) |
| `{"a":1,"a":2}` | `{"a":2}` | `{"a":2}` |
| `"a/b"` | `"a/b"` with `JSON_UNESCAPED_SLASHES`, `"a\/b"` without | `"a/b"` always |
| `"é"` | `"é"` with `JSON_UNESCAPED_UNICODE`, `"\u00e9"` without | `"é"` always |
| `"\u2028"` | stays `"\u2028"` even with `JSON_UNESCAPED_UNICODE` | prints the raw U+2028 character |
| `"\ud800"` (lone surrogate) | error 10 | error |
| `"a<TAB>b"` (raw tab in a string) | error 3 | error |
| `[1,]` | error 4 | error |
| `1e999` | decodes to `INF`; `json_encode` then fails with error 7 | error at decode: number out of range |
| 200 nested `[` at default depth | decodes (limit 512) | error: recursion limit of 128 |
| `{}` | `[]` after a round trip | `{}` |

Depth accounting differs in a way a table row cannot show. PHP counts `[` and `{` against
`$depth`, and its parser stack also gives out near 10,000 states: with `$depth` set to
2147483647, 4,998 nested arrays fit and 4,999 are a syntax error. This crate reproduces both
limits. Arrays cost 2 stack slots, objects 4, `{}` 2, and a container that has a comma costs
2 more. The limit is 9,996 slots. A syntax error is reported before a depth error.

## Name and location

The package is `molly-phpjson`, in `crates/molly-phpjson` of the
[molly workspace](https://github.com/sifrious/molly), and the workspace's other crates use it
through a path dependency. It is a publishable member of that workspace, not a separate
repository.

Reasons:

- `molly-phpjson` was free on crates.io when checked on 2026-12-23 (the crates.io API
  returned HTTP 404 for it). "molly" is the public name of the project, not a private name.
- A path dependency keeps `molly-seams` and `molly-settings` building against the same
  source, and a separate repository would need a version bump and a lockfile change in the
  workspace for every codec fix.
- The crate has no dependencies, so publishing it from the workspace needs no extra setup.

Recommendation only, not applied: `phpjson` or `php-json-compat` read better to someone who
does not know the project. Renaming means a new directory, a new package name and edits to the
workspace `Cargo.toml`, `Cargo.lock` and both dependents. Move to a separate repository at
that point if outside contributors need their own issue tracker and release cadence.

## Checking against PHP

Default `cargo test` does not need PHP. `tests/goldens.tsv` holds PHP's own output for 4,150
inputs under four flag sets. Regenerate it with PHP 8.4 from the repository root:

```sh
php crates/molly-phpjson/tests/goldens.php > crates/molly-phpjson/tests/goldens.tsv
```

`tests/float_goldens.tsv` holds PHP's text for 5,110 generated floats, including every power of
two. Regenerate it with:

```sh
php crates/molly-phpjson/tests/goldens.php floats > crates/molly-phpjson/tests/float_goldens.tsv
```

### Differential fuzz harness

`fuzz/php_differential.rs` generates seeded inputs, gives each to PHP and to this crate, and
exits non-zero on any difference. It needs PHP 8.4 on `PATH` (or `PHP=/path/to/php`, or
`--php`). It is a Cargo example, so `cargo test` compiles it but never runs it.

```sh
cargo run --release -p molly-phpjson --example php_differential -- --seeds 1,2,3,4
```

Options: `--seeds 1,2,3` (default `1`), `--count 4000` random inputs per seed, `--floats N`
generated floats per seed (default 0), `--php PATH`. With `--floats N` above 0, each seed also
gets every power of two and the doubles on both sides of it.
Exit status is 0 for no differences, 1 for differences (the first ten per seed are printed
with both answers) and 2 when PHP cannot be run.

Each seed produces about 8,100 inputs from:

1. random JSON values with random spacing, number forms, string escapes and key shapes;
2. one to three mutations of each (characters deleted, inserted, swapped, repeated or cut off,
   from a pool that includes brackets, quotes, backslashes, control characters and non-ASCII);
3. depth boundaries: nesting from `$depth - 1` to `$depth + 1` for several depths, nesting
   around the 9,996-slot parser limit with five opener shapes, and random mixes of openers.

Per input it compares the decode outcome (`json_last_error()` code, or a bad `$depth`), then,
when decoding worked, the `json_encode` bytes or error code under five flag sets. About a
quarter of the inputs decode with `JSON_BIGINT_AS_STRING`. `fuzz/oracle.php` is the PHP side.

Run on 2026-12-23 against PHP 8.4.23 (NTS, macOS):

| Seeds | Inputs | Checks | Differences |
| --- | --- | --- | --- |
| 1, 2, 3, 4, 5, 6, 7, 8, 20261208, 20261223 | 81,183 | 238,943 | 0 |

Per seed, PHP's answers covered `json_last_error()` 1, 2, 3, 4 and 10 on decode, error 1 and 7
on encode, and `ValueError` for a bad `$depth`. Every seed printed its own tally, for example
seed 1: 8,143 inputs, 24,163 checks, 0 differences, with 2,502 syntax errors, 761 depth errors,
251 control character errors, 133 UTF-16 errors, 19 state mismatches and 18,954 successful
encodes.

## License

MIT. See `LICENSE`.
