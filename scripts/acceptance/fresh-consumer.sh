#!/usr/bin/env bash
# Installs one commit of this package into new Laravel 12 and 13 applications and records what
# happened (MME-9313).
#
#   scripts/acceptance/fresh-consumer.sh [work directory]
#
# The work directory defaults to target/fresh-consumer and must not exist. The script packages
# HEAD with bin/molly-candidate, so the working tree must be clean. Composer downloads from
# Packagist. The script calls no model and starts no server.
#
# MOLLY_CORE names a built molly-core binary. Without it, the checks of the opt-in Rust bridge and
# the Rust side of the Bloom contract are NOT_RUN, not passed:
#   cargo build --locked -p molly-core
#   MOLLY_CORE="$PWD/target/debug/molly-core" scripts/acceptance/fresh-consumer.sh
#
# <work directory>/evidence holds consumers.log, results.tsv, versions.txt, the Bloom contracts and
# the bridge answers, with local paths replaced. consumers.log is the transcript acceptance check
# M10.2 names: the run ID, commit, command, versions, start and end times, exit code, outcome and
# result counts, then results.tsv and the output of every step in the order it ran. The script
# writes it on every exit after the work directory exists, including a run that stops early.
# <work directory>/logs holds the full command output, which names local paths and is not for
# committing. The exit code is 1 when a check is FAIL or BLOCKED.
set -uo pipefail

if [[ $# -gt 1 ]]; then
    echo "usage: scripts/acceptance/fresh-consumer.sh [work directory]" >&2
    exit 2
fi

root=$(cd "$(dirname "$0")/../.." && pwd -P)
for tool in php composer git zip unzip shasum; do
    command -v "$tool" >/dev/null || { echo "$tool is not on PATH." >&2; exit 2; }
done

core=${MOLLY_CORE:-}
if [[ -n $core ]]; then
    [[ -x $core ]] || { echo "MOLLY_CORE is not an executable file: $core" >&2; exit 2; }
    core=$(cd "$(dirname "$core")" && pwd -P)/$(basename "$core")
fi

invocation="scripts/acceptance/fresh-consumer.sh${1:+ <work>}"
[[ -z $core ]] || invocation="MOLLY_CORE=<molly-core> $invocation"
started=$(date +%Y-%m-%dT%H:%M:%S%z)
work=${1:-$root/target/fresh-consumer}
[[ ! -e $work ]] || { echo "$work exists. Remove it or name a new directory." >&2; exit 2; }
mkdir -p "$work/logs" "$work/evidence" "$work/molly-home" || exit 2
work=$(cd "$work" && pwd -P)
logs=$work/logs
evidence=$work/evidence
results=$evidence/results.tsv
versions=$evidence/versions.txt
printf 'consumer\tcheck\tresult\tdetail\n' >"$results"

# The consumers start with the Rust core off and keep Molly's global files inside the work directory.
unset MOLLY_RUST_CORE MOLLY_CORE DB_DATABASE DB_CONNECTION APP_ENV APP_KEY
export MOLLY_HOME=$work/molly-home

version=0.2.0-RC999
commit=$(git -C "$root" rev-parse HEAD)
failed=0

record() { # consumer check result detail
    printf '%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$4" >>"$results"
    echo "$1 $2: $3 ($4)"
    case $3 in FAIL | BLOCKED) failed=1 ;; esac
}

# Replaces the local directories in a file that goes into the evidence.
redact() {
    sed -e "s|${work//\//\\\\/}|<work>|g" -e "s|$work|<work>|g" \
        -e "s|${root//\//\\\\/}|<repository>|g" -e "s|$root|<repository>|g" \
        -e "s|${HOME//\//\\\\/}|<home>|g" -e "s|$HOME|<home>|g"
}

digest() { shasum -a 256 "$1" | cut -d' ' -f1; }

# Names a finished step and its exit code, so consumers.log can print the logs in the order they ran.
ran() { # log-name exit-code
    printf '%s\t%s\n' "$1" "$2" >>"$logs/steps.tsv"
}

count() { # result
    awk -F'\t' -v result="$1" 'NR > 1 && $3 == result { n++ } END { print n + 0 }' "$results"
}

# Writes consumers.log from the files this run produced. Runs on every exit.
write_transcript() {
    local status=$? outcome name code
    local fail blocked not_run
    fail=$(count FAIL) blocked=$(count BLOCKED) not_run=$(count NOT_RUN)
    if [[ $fail -gt 0 ]]; then
        outcome=FAIL
    elif [[ $blocked -gt 0 ]]; then
        outcome=BLOCKED
    elif [[ $status -ne 0 ]]; then
        outcome="FAIL, the script exited $status with no FAIL or BLOCKED check"
    elif [[ $not_run -gt 0 ]]; then
        outcome="PASS for the checks that ran, $not_run NOT_RUN"
    else
        outcome=PASS
    fi
    {
        echo "check M10.2"
        echo "run_id $run_id"
        echo "command $invocation"
        echo "started $started"
        echo "ended $(date +%Y-%m-%dT%H:%M:%S%z)"
        echo "exit_code $status"
        echo "outcome $outcome"
        echo "counts PASS=$(count PASS) FAIL=$fail BLOCKED=$blocked NOT_RUN=$not_run"
        cat "$versions"
        echo "--- results.tsv"
        cat "$results"
        [[ -f $logs/steps.tsv ]] && while IFS=$'\t' read -r name code; do
            echo "--- $name.log (exit $code)"
            redact <"$logs/$name.log"
        done <"$logs/steps.tsv"
    } >"$evidence/consumers.log" 2>&1
    exit "$status"
}
run_id=$(date -u +%Y%m%dT%H%M%SZ)-${commit:0:8}-$$
trap write_transcript EXIT

{
    echo "commit $commit"
    php -r '$require = json_decode(file_get_contents($argv[1]), true)["require"] ?? [];
        foreach (["php", "illuminate/support"] as $name) { echo "declared $name ".($require[$name] ?? "not declared")."\n"; }' "$root/composer.json"
    echo "php $(php -r 'echo PHP_VERSION;')"
    echo "composer $(composer --version --no-ansi 2>/dev/null | awk 'NR==1 {print $3}')"
    echo "os $(uname -s) $(uname -m)"
} >"$versions"
[[ -n $core ]] && echo "molly-core sha256 $(digest "$core")" >>"$versions"

"$root/bin/molly-candidate" "$commit" "$version" --out "$work/artifact" >"$logs/candidate.log" 2>&1
ran candidate $?
if [[ ! -f $work/artifact/sifrious-molly-${commit:0:8}.zip ]] || [[ $(tail -n1 "$logs/steps.tsv" | cut -f2) -ne 0 ]]; then
    record all candidate BLOCKED "bin/molly-candidate failed, see logs/candidate.log"
    exit 1
fi
zip_file=$work/artifact/sifrious-molly-${commit:0:8}.zip
echo "artifact sha256 $(digest "$zip_file")" >>"$versions"
record all candidate PASS "HEAD packaged as $version"

# The Rust core is the root Cargo workspace. Other Rust files the package ships are named, not failed.
if ! entries=$(unzip -Z1 "$zip_file" 2>"$logs/unzip.log") || [[ -z $entries ]]; then
    record all package-without-rust-core BLOCKED "unzip could not list the package, see logs/unzip.log"
    exit 1
fi
rust_files=$(grep -E '(\.rs$|(^|/)(Cargo\.(toml|lock)|rust-toolchain[^/]*)$|(^|/)(crates|target)/)' <<<"$entries" | paste -sd ' ' -)
if grep -Eq '^(Cargo\.(toml|lock)$|crates/|target/)' <<<"$entries"; then
    record all package-without-rust-core FAIL "the package holds the Rust workspace or build output: $rust_files"
else
    record all package-without-rust-core PASS "no root Cargo.toml, Cargo.lock, crates/ or target/; other Rust files shipped: ${rust_files:-none}"
fi

# Runs a command in the current consumer and keeps its output.
step() { # name command...
    local name=$consumer-$1 status
    shift
    (cd "$app" && "$@") >"$logs/$name.log" 2>&1
    status=$?
    ran "$name" "$status"
    return "$status"
}

# A step that later checks need. A failure here says nothing about Molly unless the check says so.
need() { # check result-on-failure name command...
    local check=$1 verdict=$2 name=$3
    shift 3
    step "$name" "$@" && return 0
    record "$consumer" "$check" "$verdict" "$name failed, see logs/$consumer-$name.log; later checks did not run"
    return 1
}

commit_app() {
    git init -q && git add -A && git -c user.name=fresh-consumer -c user.email=fresh-consumer@example.test \
        -c commit.gpgsign=false -c core.hooksPath=/dev/null commit -q -m "$1"
}

prove() { # laravel-major
    local major=$1
    consumer=laravel-$major
    app=$work/$consumer
    local out=$evidence/$consumer
    mkdir -p "$out"

    local status
    composer create-project "laravel/laravel:^$major.0" "$app" --no-interaction --no-progress --no-ansi \
        >"$logs/$consumer-create.log" 2>&1
    status=$?
    ran "$consumer-create" "$status"
    if [[ $status -ne 0 ]]; then
        record "$consumer" create BLOCKED "composer create-project failed, see logs/$consumer-create.log"
        return
    fi
    need create BLOCKED pest-remove composer remove --dev phpunit/phpunit --no-update --no-interaction || return
    need create BLOCKED pest-require composer require --dev 'pestphp/pest:^4.7' 'pestphp/pest-plugin-laravel:^4.1' -W --no-interaction --no-progress || return
    need create BLOCKED pest-init ./vendor/bin/pest --init </dev/null || return
    need create BLOCKED app-tests-before ./vendor/bin/pest || return
    need create BLOCKED commit commit_app Start || return
    record "$consumer" create PASS "new application with Pest, its own suite green"

    need install FAIL repository composer config repositories.molly-candidate artifact "$work/artifact" || return
    need install FAIL require composer require --dev "sifrious/molly:$version" --no-interaction --no-progress || return
    need install FAIL publish php artisan vendor:publish --tag=molly-config --no-interaction || return
    need install FAIL migrate php artisan migrate --force --no-interaction || return
    need install FAIL list php artisan list molly --no-ansi || return
    record "$consumer" install PASS "composer require, config publish, migrate and artisan list molly exit 0"
    {
        echo "$consumer laravel/framework $(cd "$app" && composer show laravel/framework --no-ansi 2>/dev/null | awk '$1=="versions" {print $NF}')"
        echo "$consumer composer.lock sha256 $(digest "$app/composer.lock")"
    } >>"$versions"

    # The suite Laravel ships was green in create. Red here means the install broke the application.
    local suite=$logs/$consumer-app-tests.xml counts
    step app-tests ./vendor/bin/pest --log-junit "$suite"
    status=$?
    counts=$(php -r '$s = simplexml_load_file($argv[1])->testsuite;
        printf("%d tests, %d failures, %d errors, %d skipped", $s["tests"], $s["failures"], $s["errors"], $s["skipped"]);' "$suite" 2>/dev/null) \
        || counts="no JUnit report"
    if [[ $status -eq 0 && $counts =~ ^[1-9][0-9]*\ tests,\ 0\ failures,\ 0\ errors, ]]; then
        record "$consumer" app-tests PASS "$counts in the application's own suite with Molly installed"
    else
        record "$consumer" app-tests FAIL "Pest exited $status: $counts, see logs/$consumer-app-tests.log"
    fi

    if command -v molly-core >/dev/null 2>&1; then
        record "$consumer" no-rust-binary BLOCKED "a molly-core is on PATH, so this run cannot show the package works without one"
        return
    fi

    cat >"$work/probe.php" <<'PHP'
<?php
// Prints what the Rust bridge of the installed package answers in this application.
require getcwd().'/vendor/autoload.php';
$app = require getcwd().'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
$status = app(Sifrious\Molly\Native\RustCore::class)->status();
$counter = app(Sifrious\Molly\Complexity\Support\LineClassifier::class);
$samples = [
    "<?php\n\n// note\nreturn 1; /* a\nb */\n",
    "a();\r\n\r\n# hash\r\n/* open\r\n",
    "",
];
$answers = [];
foreach ($samples as $sample) {
    $answers[] = $counter->countWithEngine($sample, 'php');
}
echo json_encode(['status' => $status, 'line_counts' => $answers], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
PHP
    need bridge-off FAIL probe-off php "$work/probe.php" || return
    redact <"$logs/$consumer-probe-off.log" >"$out/bridge-off.json"
    if php -r '$d = json_decode(file_get_contents($argv[1]), true); if ($d["status"]["state"] !== "disabled") exit(1);
        foreach ($d["line_counts"] as $c) { if ($c["engine"] !== "php" || $c["fallback"] !== null) exit(1); }' "$out/bridge-off.json"; then
        record "$consumer" bridge-off PASS "MOLLY_RUST_CORE unset: state disabled, PHP counts, no fallback"
    else
        record "$consumer" bridge-off FAIL "see $consumer/bridge-off.json"
    fi

    need bridge-missing FAIL probe-missing env MOLLY_RUST_CORE="$work/no-such-molly-core" php "$work/probe.php" || return
    redact <"$logs/$consumer-probe-missing.log" >"$out/bridge-missing.json"
    if php -r '$d = json_decode(file_get_contents($argv[1]), true); if ($d["status"]["reason"] !== "rust_core_binary_missing") exit(1);
        foreach ($d["line_counts"] as $c) { if ($c["engine"] !== "php" || $c["fallback"]["reason"] !== "rust_core_binary_missing") exit(1); }' "$out/bridge-missing.json"; then
        record "$consumer" bridge-missing PASS "MOLLY_RUST_CORE names no file: PHP counts and says rust_core_binary_missing"
    else
        record "$consumer" bridge-missing FAIL "see $consumer/bridge-missing.json"
    fi

    need demo FAIL demo php artisan molly:demo --json || return
    record "$consumer" demo PASS "molly:demo saved demo-greeting without a model"
    # Only a failed assertion is the expected red. A missing test file or a broken Pest is not.
    # The JUnit log is read because Pest's console output changes when a coding agent runs it.
    local junit=$logs/$consumer-demo-test.xml
    step demo-test ./vendor/bin/pest --log-junit "$junit" tests/Feature/GreetingTest.php
    status=$?
    if [[ $status -eq 0 ]]; then
        record "$consumer" demo-test-red FAIL "the protected test passed before any change"
    elif [[ $status -eq 1 ]] && grep -q 'errors="0" failures="1"' "$junit" && grep -q 'ExpectationFailedException' "$junit"; then
        record "$consumer" demo-test-red PASS "the protected test fails its assertion before any change"
    else
        record "$consumer" demo-test-red FAIL "Pest exited $status without one failed assertion, see logs/$consumer-demo-test.log"
    fi

    local workspace_id=00000000-0000-4000-8000-000000000001 base
    base=$(git -C "$app" rev-parse HEAD)
    local contract=$app/.molly/bloom-contract.json
    need bloom-php FAIL bloom-php php artisan molly:bloom-contract demo-greeting \
        --workspace-id="$workspace_id" --branch=main --base-sha="$base" --json || return
    if ! cp "$contract" "$work/$consumer-contract-php.json"; then
        record "$consumer" bloom-php FAIL "no .molly/bloom-contract.json was written"
        return
    fi
    redact <"$work/$consumer-contract-php.json" >"$out/bloom-contract.php.json"
    echo >>"$out/bloom-contract.php.json"
    record "$consumer" bloom-php PASS "molly:bloom-contract wrote .molly/bloom-contract.json"

    if [[ -z $core ]]; then
        record "$consumer" bridge-on NOT_RUN "MOLLY_CORE is not set"
        record "$consumer" bloom-parity NOT_RUN "MOLLY_CORE is not set"
        return
    fi

    if need bridge-on FAIL probe-on env MOLLY_RUST_CORE="$core" php "$work/probe.php"; then
        redact <"$logs/$consumer-probe-on.log" >"$out/bridge-on.json"
        if php -r '$on = json_decode(file_get_contents($argv[1]), true); $off = json_decode(file_get_contents($argv[2]), true);
            if ($on["status"]["state"] !== "ready") exit(1);
            foreach ($on["line_counts"] as $i => $c) { if ($c["engine"] !== "rust" || $c["counts"] !== $off["line_counts"][$i]["counts"]) exit(1); }' \
            "$out/bridge-on.json" "$out/bridge-off.json"; then
            record "$consumer" bridge-on PASS "MOLLY_RUST_CORE set: state ready, Rust counts equal PHP counts"
        else
            record "$consumer" bridge-on FAIL "see $consumer/bridge-on.json"
        fi
    fi

    # The acceptance test ID is random in PHP, so Rust is given the one PHP chose.
    local test_id
    test_id=$(php -r '$d = json_decode(file_get_contents($argv[1]), true); echo $d["acceptance_tests"][0]["id"] ?? "";' "$work/$consumer-contract-php.json")
    rm -f "$contract"
    local rust=("$core" bloom-contract demo-greeting --workspace="$app" --database="$app/database/database.sqlite"
        --workspace-id="$workspace_id" --branch=main --base-sha="$base" --acceptance-test-id="$test_id" --json)

    # The application as Laravel ships it.
    if step bloom-rust "${rust[@]}"; then
        compare_contract bloom-parity
        return
    fi
    record "$consumer" bloom-parity FAIL "molly-core refused the new application: $(head -n1 "$logs/$consumer-bloom-rust.log" | redact)"

    # The same application without the .env lines that use ${...}, to compare the rest of the contract.
    if ! grep -q '\${' "$app/.env"; then
        return
    fi
    cp "$app/.env" "$work/$consumer.env"
    grep -v '\${' "$work/$consumer.env" >"$app/.env"
    if step bloom-rust-plain-env "${rust[@]}"; then
        compare_contract bloom-parity-plain-env
    else
        record "$consumer" bloom-parity-plain-env FAIL "molly-core failed, see logs/$consumer-bloom-rust-plain-env.log"
    fi
    cp "$work/$consumer.env" "$app/.env"
}

# Compares the contract molly-core just wrote with the one PHP wrote. Uses the locals of prove.
compare_contract() { # check
    if [[ ! -f $contract ]]; then
        record "$consumer" "$1" FAIL "molly-core wrote no contract"
        return
    fi
    redact <"$contract" >"$out/bloom-contract.rust.json"
    echo >>"$out/bloom-contract.rust.json"
    if cmp -s "$work/$consumer-contract-php.json" "$contract"; then
        record "$consumer" "$1" PASS "PHP and Rust wrote the same bytes, sha256 $(digest "$contract")"
    else
        record "$consumer" "$1" FAIL "PHP and Rust wrote different contracts"
    fi
}

prove 12
prove 13
record all model-run NOT_RUN "molly:start needs a local model, which this script does not call"

echo "Evidence: $evidence"
exit "$failed"
