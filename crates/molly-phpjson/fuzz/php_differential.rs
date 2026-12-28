//! Differential fuzz harness: runs PHP and `molly-phpjson` on the same inputs and fails on
//! any difference.
//!
//! ```text
//! cargo run --release -p molly-phpjson --example php_differential -- --seeds 1,2,3,4
//! ```
//!
//! Options: `--seeds A,B,C` (default `1`), `--count N` random inputs per seed (default 4000),
//! `--floats N` generated floats per seed (default 0), `--php PATH` (default `$PHP` or `php`).
//! It needs PHP 8.4 and is not part of `cargo test`.
//!
//! Each seed builds three kinds of input, then PHP's `json_decode` and `json_encode` and
//! this crate answer each one:
//!
//! 1. Random JSON values written with random spacing, number forms, escapes and key shapes.
//! 2. Mutations of those texts: characters deleted, inserted (control characters,
//!    brackets, quotes, backslashes, non-ASCII), swapped, repeated or cut off.
//! 3. Depth boundaries: nesting at and around the `$depth` limit, and around the 9,996
//!    parser-stack limit with four different opening shapes, plus random mixes.
//!
//! `--floats N` adds a fourth kind: N floats, about half of them short binary fractions, plus every
//! power of two and the doubles on both sides of it. Short binary fractions are often exactly
//! halfway between two shortest decimals, where PHP takes the one with the even last digit.
//! The first three kinds are the same with and without it.
//!
//! The checks per input are the decode outcome (`json_last_error()` code, or a bad `$depth`),
//! then, for a text that decodes, `json_encode` bytes or error code under five flag sets.

use molly_phpjson::{
    DecodeError, DecodeOptions, EncodeError, ErrorCode, Options, decode_error_code, decode_with,
    encode,
};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, ExitCode};

/// SplitMix64: small, seedable and the same on every platform.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn range(&mut self, low: i64, high: i64) -> i64 {
        low + self.below((high - low + 1) as usize) as i64
    }

    fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

struct Case {
    text: String,
    depth: usize,
    bigint: bool,
}

const SPACE: [&str; 6] = ["", "", "", " ", "\n", "\t \r\n"];
const WORDS: [&str; 6] = ["true", "false", "null", "TRUE", "nul", "tru"];
const KEYS: [&str; 14] = [
    "a",
    "b",
    "0",
    "1",
    "-1",
    "01",
    "-0",
    "",
    "é",
    "日本",
    "a/b",
    "9223372036854775807",
    "9223372036854775808",
    "\\u0000x",
];
const STRINGS: [&str; 16] = [
    "",
    "a",
    "a/b",
    "é",
    "日本語",
    "😀",
    "\\u00e9",
    "\\ud83d\\ude00",
    "\\ud800",
    "\\udc00",
    "\\n\\t\\\\",
    "\\/",
    "\\u2028",
    "\u{2028}",
    "\\u0000",
    "\u{7f}",
];
const INTERESTING: [char; 30] = [
    '[', ']', '{', '}', ',', ':', '"', '\\', '/', 'u', 'e', 'E', '.', '-', '+', '0', '1', '9', ' ',
    '\u{0}', '\u{1}', '\u{1f}', '\t', '\n', '\u{7f}', 'é', '😀', '\u{2028}', 't', 'n',
];

fn number(rng: &mut Rng) -> String {
    match rng.below(9) {
        0 => rng.range(-1000, 1000).to_string(),
        1 => format!("{}.{}", rng.range(-100_000, 100_000), rng.below(1_000_000)),
        2 => format!(
            "{}.{}e{}",
            rng.range(1, 9),
            rng.below(100_000),
            rng.range(-330, 310)
        ),
        3 => format!("{}e{}", rng.range(1, 9), rng.range(-30, 30)),
        4 => format!("{}{}", rng.range(1, 999_999_999), "0".repeat(rng.below(14))),
        5 => rng
            .pick(&[
                "9223372036854775807",
                "9223372036854775808",
                "-9223372036854775808",
                "-9223372036854775809",
                "18446744073709551616",
                "-0",
                "-0.0",
                "0e0",
                "1e999",
                "-1e999",
                "5e-324",
                "1.7976931348623157e308",
            ])
            .to_string(),
        6 => format!("{}.0", rng.range(-50, 50)),
        7 => format!("{}E+{}", rng.range(0, 9), rng.range(0, 25)),
        _ => format!("0.{}{}", "0".repeat(rng.below(8)), rng.range(1, 99_999)),
    }
}

/// Returns the text and the deepest nesting it holds.
fn value(rng: &mut Rng, level: usize, out: &mut String) -> usize {
    let space = |rng: &mut Rng, out: &mut String| out.push_str(rng.pick(&SPACE));
    let kinds = if level >= 4 { 5 } else { 8 };
    match rng.below(kinds) {
        0 | 1 => {
            out.push_str(&number(rng));
            0
        }
        2 => {
            let _ = write!(out, "\"{}\"", rng.pick(&STRINGS));
            0
        }
        3 => {
            out.push_str(rng.pick(&WORDS));
            0
        }
        4 => {
            out.push_str(if rng.chance(2) { "[]" } else { "{}" });
            1
        }
        5 | 6 => {
            let mut nesting = 0;
            out.push('[');
            for index in 0..rng.below(4) {
                if index > 0 {
                    out.push(',');
                }
                space(rng, out);
                nesting = nesting.max(value(rng, level + 1, out));
                space(rng, out);
            }
            out.push(']');
            nesting + 1
        }
        _ => {
            let mut nesting = 0;
            out.push('{');
            for index in 0..rng.below(4) {
                if index > 0 {
                    out.push(',');
                }
                space(rng, out);
                let _ = write!(out, "\"{}\"", rng.pick(&KEYS));
                space(rng, out);
                out.push(':');
                space(rng, out);
                nesting = nesting.max(value(rng, level + 1, out));
                space(rng, out);
            }
            out.push('}');
            nesting + 1
        }
    }
}

fn mutate(rng: &mut Rng, text: &str) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    for _ in 0..=rng.below(3) {
        let at = rng.below(chars.len() + 1);
        match rng.below(6) {
            0 if at < chars.len() => {
                chars.remove(at);
            }
            1 | 2 => chars.insert(at, *rng.pick(&INTERESTING)),
            3 if at + 1 < chars.len() => chars.swap(at, at + 1),
            4 if at < chars.len() => {
                let copy = chars[at];
                chars.insert(at, copy);
            }
            5 => chars.truncate(at),
            _ => {}
        }
    }

    chars.into_iter().collect()
}

/// `count` nested openers, an innermost `1`, then the matching closers.
fn nested(openers: &[&str], count: usize) -> String {
    let mut text = String::new();
    let mut closers = Vec::new();
    for index in 0..count {
        let opener = openers[index % openers.len()];
        text.push_str(opener);
        closers.push(if opener.starts_with('[') { ']' } else { '}' });
    }
    text.push('1');
    text.extend(closers.iter().rev());

    text
}

fn boundary_cases(rng: &mut Rng, cases: &mut Vec<Case>) {
    const HUGE: usize = 2_147_483_647;
    let mut add = |text: String, depth: usize| {
        cases.push(Case {
            text,
            depth,
            bigint: false,
        });
    };

    // At `$depth`: `$depth` nested arrays need a `$depth` of at least `$depth + 1`.
    for depth in [1usize, 2, 3, 4, 5, 64, 512] {
        for count in depth.saturating_sub(1)..=depth + 1 {
            for openers in [&["["][..], &["{\"a\":"], &["[", "{\"a\":"]] {
                add(nested(openers, count), depth);
            }
            add(format!("{}{}", "[".repeat(count), "]".repeat(count)), depth);
            add(
                format!("{}{}", "{\"a\":".repeat(count) + "{}", "}".repeat(count)),
                depth,
            );
        }
    }
    add("[]".to_owned(), 0);
    add("1".to_owned(), HUGE);
    add("1".to_owned(), HUGE + 1);

    // At the parser stack limit (9,996): the openers cost 2, 4, 4 and 6 each.
    for (openers, estimate) in [
        (&["["][..], 4998),
        (&["{\"a\":"][..], 2499),
        (&["[1,"][..], 2499),
        (&["{\"a\":1,\"b\":"][..], 1666),
        (&["[", "{\"a\":"][..], 3332),
    ] {
        for count in estimate - 3..=estimate + 3 {
            add(nested(openers, count), HUGE);
        }
    }
    for _ in 0..12 {
        let openers = [
            "[",
            "{\"a\":",
            "[1,",
            "{\"a\":1,\"b\":",
            "{\"a\":{}}",
            "[[],",
        ];
        let chosen: Vec<&str> = (0..=rng.below(3)).map(|_| *rng.pick(&openers)).collect();
        // The closers of "{\"a\":{}}" and "[[]," are not plain, so keep them out of `nested`.
        let plain: Vec<&str> = chosen
            .into_iter()
            .filter(|opener| !opener.ends_with("{}}") && *opener != "[[],")
            .collect();
        if plain.is_empty() {
            continue;
        }
        add(nested(&plain, rng.range(1500, 5200) as usize), HUGE);
    }
}

fn random_cases(rng: &mut Rng, count: usize) -> Vec<Case> {
    let mut cases = Vec::new();
    boundary_cases(rng, &mut cases);

    for _ in 0..count {
        let mut text = String::new();
        let nesting = value(rng, 0, &mut text);
        let depth = match rng.below(8) {
            0 => nesting.saturating_sub(1),
            1 => nesting,
            2 => nesting + 1,
            3 => *rng.pick(&[1, 2, 3, 5, 64]),
            _ => 512,
        };
        let bigint = rng.chance(4);
        if rng.chance(2) {
            let padded = format!("{}{}{}", rng.pick(&SPACE), text, rng.pick(&SPACE));
            cases.push(Case {
                text: padded,
                depth,
                bigint,
            });
        } else {
            cases.push(Case {
                text: text.clone(),
                depth,
                bigint,
            });
        }
        for _ in 0..rng.below(3) {
            cases.push(Case {
                text: mutate(rng, &text),
                depth,
                bigint,
            });
        }
    }

    cases
}

/// `count` floats, then every power of two with the double below it and the double above it.
fn float_cases(rng: &mut Rng, count: usize) -> Vec<f64> {
    let mut floats = Vec::new();
    while floats.len() < count {
        let negative = rng.chance(2);
        let float = if rng.chance(2) {
            // An integer of up to 53 bits, divided by a power of two.
            let bits = 53 - rng.below(12);
            let mantissa = (rng.next() >> (64 - bits)) as f64;
            mantissa / (1u64 << rng.below(20)) as f64
        } else {
            f64::from_bits(rng.next() >> 1)
        };
        if float.is_finite() {
            floats.push(if negative { -float } else { float });
        }
    }
    let subnormal = (0..52).map(|shift| 1u64 << shift);
    let normal = (1..2047).map(|exponent: u64| exponent << 52);
    for bits in subnormal.chain(normal) {
        floats.extend([bits - 1, bits, bits + 1].map(f64::from_bits));
    }

    floats
}

/// Whether `value` is exactly halfway between two decimals of its shortest length: its exact
/// decimal expansion is one digit longer and ends in 5.
fn is_tie(value: f64) -> bool {
    let digits = |scientific: String| {
        let mantissa = scientific.split('e').next().unwrap_or_default();
        let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();

        digits.trim_end_matches('0').to_owned()
    };
    // No double has more than 767 significant decimal digits.
    let exact = digits(format!("{value:.766e}"));

    exact.ends_with('5') && exact.len() == digits(format!("{value:e}")).len() + 1
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::new();
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }

    out
}

fn flag_sets() -> Vec<Options> {
    let default = Options::default();

    vec![
        default,
        Options {
            preserve_zero_fraction: true,
            ..default
        },
        Options {
            escape_unicode: true,
            ..default
        },
        Options {
            escape_unicode: true,
            pretty_print: true,
            ..default
        },
        Options {
            preserve_zero_fraction: true,
            pretty_print: true,
            ..default
        },
    ]
}

/// What this crate says, in the same format as `fuzz/oracle.php` prints.
fn rust_line(case: &Case, sets: &[Options]) -> String {
    let options = DecodeOptions {
        depth: case.depth,
        bigint_as_string: case.bigint,
    };
    let value = match decode_with(&case.text, options) {
        Ok(value) => value,
        Err(DecodeError::BadDepth | DecodeError::DepthTooLarge) => return "V".to_owned(),
        Err(error) => {
            let code = if error == DecodeError::Syntax {
                decode_error_code(&case.text, case.depth)
            } else {
                error.php_error_code()
            };
            return format!("D{}", code.code());
        }
    };
    let mut fields = vec!["O".to_owned()];
    for options in sets {
        fields.push(match encode(&value, *options) {
            Ok(text) => hex(text.as_bytes()),
            Err(error @ (EncodeError::NonFinite | EncodeError::Depth)) => {
                format!("E{}", error.php_error_code().code())
            }
        });
    }

    fields.join("\t")
}

fn describe(line: &str) -> String {
    if let Some(code) = line.strip_prefix('D') {
        let message = code
            .parse()
            .ok()
            .and_then(ErrorCode::from_code)
            .map_or("unknown", ErrorCode::message);
        return format!("decode error {code} ({message})");
    }

    line.to_owned()
}

fn run_seed(seed: u64, count: usize, float_count: usize, php: &str) -> Result<usize, String> {
    let mut rng = Rng(seed);
    let mut cases = random_cases(&mut rng, count);
    let floats = if float_count > 0 {
        float_cases(&mut rng, float_count)
    } else {
        Vec::new()
    };
    let first_float = cases.len();
    cases.extend(floats.iter().map(|float| Case {
        text: format!("{float:e}"),
        depth: 512,
        bigint: false,
    }));
    let sets = flag_sets();
    let flags: Vec<String> = sets.iter().map(|set| set.php_flags().to_string()).collect();

    let directory = std::env::temp_dir().join(format!("molly-phpjson-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let input = directory.join(format!("seed-{seed}.tsv"));
    let mut file =
        std::io::BufWriter::new(std::fs::File::create(&input).map_err(|e| e.to_string())?);
    for case in &cases {
        writeln!(
            file,
            "{}\t{}\t{}",
            hex(case.text.as_bytes()),
            case.depth,
            u8::from(case.bigint)
        )
        .map_err(|error| error.to_string())?;
    }
    file.flush().map_err(|error| error.to_string())?;
    drop(file);

    let oracle = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/oracle.php");
    let output = Command::new(php)
        .arg(oracle)
        .arg(&input)
        .arg(flags.join(","))
        .output()
        .map_err(|error| format!("could not run {php}: {error}"))?;
    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_dir(&directory);
    if !output.status.success() {
        return Err(format!(
            "php failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let stdout = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
    let expected: Vec<&str> = stdout.lines().collect();
    if expected.len() != cases.len() {
        return Err(format!(
            "php answered {} of {} cases",
            expected.len(),
            cases.len()
        ));
    }

    let mut differences = 0;
    let mut float_differences = 0;
    let mut checks = 0;
    // How often PHP gave each answer, so a run shows which codes it reached.
    let mut outcomes: BTreeMap<String, usize> = BTreeMap::new();
    for (index, (case, php_line)) in cases.iter().zip(expected).enumerate() {
        for field in php_line.split('\t') {
            let kind = if field.starts_with('E') || field.starts_with('D') || field == "V" {
                field
            } else {
                "ok"
            };
            *outcomes.entry(kind.to_owned()).or_default() += 1;
        }
        let rust = rust_line(case, &sets);
        checks += rust.split('\t').count();
        if rust != php_line {
            differences += 1;
            float_differences += usize::from(index >= first_float);
            if differences <= 10 {
                let shown: String = case.text.chars().take(120).collect();
                eprintln!(
                    "seed {seed}: DIFFERENT for {shown:?} (depth {}, bigint {})\n  php:  {}\n  rust: {}",
                    case.depth,
                    case.bigint,
                    describe(php_line),
                    describe(&rust)
                );
            }
        }
    }
    println!(
        "seed {seed}: {} inputs, {checks} checks, {differences} differences",
        cases.len()
    );
    if !floats.is_empty() {
        println!(
            "  floats: {} values, {} ties, {float_differences} differences",
            floats.len(),
            floats.iter().filter(|float| is_tie(**float)).count()
        );
    }
    let summary: Vec<String> = outcomes
        .iter()
        .map(|(kind, number)| format!("{kind}={number}"))
        .collect();
    println!("  php answers: {}", summary.join(" "));

    Ok(differences)
}

fn main() -> ExitCode {
    let mut seeds = vec![1u64];
    let mut count = 4000;
    let mut floats = 0;
    let mut php = std::env::var("PHP").unwrap_or_else(|_| "php".to_owned());
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next();
        match (flag.as_str(), value) {
            ("--seeds", Some(list)) => {
                seeds = list
                    .split(',')
                    .filter_map(|seed| seed.parse().ok())
                    .collect();
            }
            ("--count", Some(number)) => count = number.parse().unwrap_or(count),
            ("--floats", Some(number)) => floats = number.parse().unwrap_or(floats),
            ("--php", Some(path)) => php = path,
            _ => {
                eprintln!(
                    "usage: php_differential [--seeds 1,2,3] [--count 4000] [--floats 0] [--php PATH]"
                );
                return ExitCode::from(2);
            }
        }
    }

    let mut failed = false;
    for seed in seeds {
        match run_seed(seed, count, floats, &php) {
            Ok(0) => {}
            Ok(_) => failed = true,
            Err(message) => {
                eprintln!("seed {seed}: {message}");
                return ExitCode::from(2);
            }
        }
    }

    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
