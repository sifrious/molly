#!/usr/bin/env bash
# Runs the package suite of one commit on PHP 8.3, 8.4 and 8.5, each with Laravel 12 and 13 and
# with the lowest and the highest dependencies Composer resolves, and records what happened
# (acceptance check M10.1, MME-6365). No GitHub workflow runs these twelve lanes.
#
#   scripts/acceptance/package-matrix.sh [work directory]
#
# The work directory defaults to target/package-matrix and must not exist. Each lane tests a clone
# of HEAD, so the working tree must be clean. Composer downloads from Packagist.
#
# MOLLY_MATRIX_PHP_8_3, MOLLY_MATRIX_PHP_8_4 and MOLLY_MATRIX_PHP_8_5 name the PHP binary of a
# lane. Without one, the script looks for php8.3 on PATH and for Homebrew's php@8.3, and likewise
# for the other two. A lane without a binary of its own PHP line is BLOCKED, not passed:
#   MOLLY_MATRIX_PHP_8_3=/opt/php83/bin/php scripts/acceptance/package-matrix.sh
#
# <work directory>/evidence holds ci-matrix.json and one junit.xml per lane that ran Pest, with
# test file paths relative to the package. <work directory>/logs holds the full output of each
# lane, which names local paths. The exit code is 1 unless all twelve lanes are PASS.
set -uo pipefail

if [[ $# -gt 1 ]]; then
    echo "usage: scripts/acceptance/package-matrix.sh [work directory]" >&2
    exit 2
fi

root=$(cd "$(dirname "$0")/../.." && pwd -P)
for tool in php composer git shasum; do
    command -v "$tool" >/dev/null || { echo "$tool is not on PATH." >&2; exit 2; }
done
if [[ -n $(git -C "$root" status --porcelain) ]]; then
    echo "$root has uncommitted changes. The lanes test a commit, so commit or remove them." >&2
    exit 2
fi

work=${1:-$root/target/package-matrix}
[[ ! -e $work ]] || { echo "$work exists. Remove it or name a new directory." >&2; exit 2; }
mkdir -p "$work/logs" "$work/evidence" "$work/lanes" "$work/bin" || exit 2
work=$(cd "$work" && pwd -P)
logs=$work/logs
evidence=$work/evidence
rows=$work/lanes.tsv
: >"$rows"

# The suite must not read the Molly or Laravel settings of the shell that started the script.
unset MOLLY_RUST_CORE MOLLY_CORE DB_DATABASE DB_CONNECTION APP_ENV APP_KEY

commit=$(git -C "$root" rev-parse HEAD)
started=$(date +%Y-%m-%dT%H:%M:%S%z)
failed=0

record() { # lane php laravel dependencies result detail [php-version framework lock-sha256 exit tests failures errors skipped]
    local IFS=$'\t'
    printf '%s\n' "$*" >>"$rows"
    echo "$1: $5 ($6)"
    [[ $5 == PASS ]] || failed=1
}

# Prints the PHP binary of a line such as 8.4, or nothing.
binary() {
    local name=MOLLY_MATRIX_PHP_${1/./_}
    if [[ -n ${!name:-} ]]; then
        echo "${!name}"
    elif command -v "php$1" >/dev/null; then
        command -v "php$1"
    elif [[ -x /opt/homebrew/opt/php@$1/bin/php ]]; then
        echo "/opt/homebrew/opt/php@$1/bin/php"
    fi
}

# Runs a command in the current lane and adds its output to the lane's log.
step() {
    echo "\$ $*" >>"$log"
    (cd "$dir" && "$@") >>"$log" 2>&1
}

lane() { # php laravel dependencies
    local line=$1 laravel=$2 dependencies=$3
    local lane=php-$line-laravel-$laravel-$dependencies
    local php version
    php=$(binary "$line")
    if [[ -z $php ]]; then
        record "$lane" "$line" "$laravel" "$dependencies" BLOCKED "no PHP $line binary found; set MOLLY_MATRIX_PHP_${line/./_}"
        return
    fi
    if [[ ! -f $php || ! -x $php ]]; then
        record "$lane" "$line" "$laravel" "$dependencies" BLOCKED "$php is not an executable file"
        return
    fi
    version=$("$php" -r 'echo PHP_VERSION;' 2>/dev/null)
    if [[ $version != "$line".* ]]; then
        record "$lane" "$line" "$laravel" "$dependencies" BLOCKED "$php is PHP ${version:-of an unknown version}, not PHP $line"
        return
    fi

    # Composer, Pest and every process the suite starts find this lane's PHP first.
    local shim=$work/bin/php-$line
    if [[ ! -e $shim/php ]]; then
        mkdir -p "$shim"
        printf '#!/bin/sh\nexec "%s" "$@"\n' "$php" >"$shim/php"
        chmod +x "$shim/php"
    fi
    local PATH=$shim:$PATH
    dir=$work/lanes/$lane
    log=$logs/$lane.log
    {
        echo "check M10.1 lane $lane commit $commit"
        echo "php $version ($php)"
        echo "started $(date +%Y-%m-%dT%H:%M:%S%z)"
    } >"$log"

    if ! git clone -q --shared --no-checkout "$root" "$dir" >>"$log" 2>&1 || ! step git checkout -q --detach "$commit"; then
        record "$lane" "$line" "$laravel" "$dependencies" BLOCKED "git could not clone the commit, see logs/$lane.log" "$version"
        return
    fi

    # The lane resolves its own dependencies: no committed lock, and its own PHP in place of the
    # PHP 8.3 platform that composer.json sets for the lock. Testbench 10 needs Laravel 12, and
    # Testbench 11 needs Laravel 13.
    local testbench=$((laravel - 2)) update=(composer update --prefer-stable --no-interaction --no-progress --no-ansi)
    [[ $dependencies == lowest ]] && update+=(--prefer-lowest)
    rm -f "$dir/composer.lock"
    if ! step composer config --unset platform.php ||
        ! step composer require --dev --no-update --no-interaction "orchestra/testbench:^$testbench.0" ||
        ! step "${update[@]}"; then
        echo "finished $(date +%Y-%m-%dT%H:%M:%S%z)" >>"$log"
        record "$lane" "$line" "$laravel" "$dependencies" FAIL "Composer could not install the dependencies, see logs/$lane.log" "$version"
        return
    fi
    local framework lock
    framework=$(php -r 'foreach (json_decode(file_get_contents($argv[1]), true)["packages"] ?? [] as $p) { if ($p["name"] === "laravel/framework") echo $p["version"]; }' "$dir/composer.lock")
    lock=$(shasum -a 256 "$dir/composer.lock" | cut -d' ' -f1)

    local junit=$dir/junit.xml status counts
    step vendor/bin/pest --colors=never --fail-on-warning --fail-on-risky --fail-on-phpunit-warning "--log-junit=$junit"
    status=$?
    echo "exit code $status" >>"$log"
    echo "finished $(date +%Y-%m-%dT%H:%M:%S%z)" >>"$log"
    if ! counts=$(php -r '$x = @simplexml_load_file($argv[1]); if ($x === false) exit(1); $n = [0, 0, 0, 0];
        foreach ($x->testsuite as $s) { foreach (["tests", "failures", "errors", "skipped"] as $i => $k) { $n[$i] += (int) $s[$k]; } }
        echo implode("\t", $n);' "$junit" 2>/dev/null); then
        record "$lane" "$line" "$laravel" "$dependencies" FAIL "Pest exited $status and wrote no junit file, see logs/$lane.log" "$version" "$framework" "$lock" "$status"
        return
    fi
    mkdir -p "$evidence/$lane"
    sed "s|$dir/||g" "$junit" >"$evidence/$lane/junit.xml"

    local tests failures errors skipped result=FAIL
    IFS=$'\t' read -r tests failures errors skipped <<<"$counts"
    [[ $status -eq 0 && $tests -gt 0 && $failures -eq 0 && $errors -eq 0 ]] && result=PASS
    record "$lane" "$line" "$laravel" "$dependencies" "$result" "$tests tests, $failures failures, $errors errors, $skipped skipped" \
        "$version" "$framework" "$lock" "$status" "$tests" "$failures" "$errors" "$skipped"
}

for line in 8.3 8.4 8.5; do
    for laravel in 12 13; do
        for dependencies in lowest highest; do
            lane "$line" "$laravel" "$dependencies"
        done
    done
done

php -r '
    [, $rows, $out, $commit, $started, $finished, $os, $composer] = $argv;
    $lanes = [];
    foreach (file($rows, FILE_IGNORE_NEW_LINES) as $row) {
        $f = array_map(fn (string $v) => $v === "" ? null : $v, array_pad(explode("\t", $row), 14, ""));
        $number = fn (?string $v) => $v === null ? null : (int) $v;
        $lanes[] = [
            "lane" => $f[0], "php" => $f[1], "laravel" => $f[2], "dependencies" => $f[3], "result" => $f[4], "detail" => $f[5],
            "php_version" => $f[6], "laravel_framework" => $f[7], "composer_lock_sha256" => $f[8], "exit_code" => $number($f[9]),
            "counts" => $f[10] === null ? null : ["tests" => (int) $f[10], "failures" => (int) $f[11], "errors" => (int) $f[12], "skipped" => (int) $f[13]],
            "junit" => $f[10] === null ? null : $f[0]."/junit.xml",
        ];
    }
    file_put_contents($out, json_encode([
        "schema" => "molly.package-matrix/1", "check" => "M10.1", "commit" => $commit, "os" => $os, "composer" => $composer,
        "started_at" => $started, "finished_at" => $finished, "lanes" => $lanes,
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n");
' "$rows" "$evidence/ci-matrix.json" "$commit" "$started" "$(date +%Y-%m-%dT%H:%M:%S%z)" "$(uname -s) $(uname -m)" \
    "$(composer --version --no-ansi 2>/dev/null | awk 'NR==1 {print $3}')" || exit 2

echo "Evidence: $evidence"
exit "$failed"
