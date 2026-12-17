#!/usr/bin/env bash
# Runs `molly-core verify` on generated fixtures and records what the sandbox of macOS stopped
# (MME-9798 and MME-9801). Each case gets a directory with its `verdict.json`, the command, the exit code and a
# line about what happened. `summary.txt` has one line per case.
#
#   scripts/containment-proof.sh [output directory]
#
# Build the binary first: cargo build --locked --release -p molly-core --offline
# MOLLY_CORE names another binary. The Pest case needs `php` in the PATH and a `vendor/` from
# `composer install` in the root of this repository. Without them it is skipped, not passed.
#
# The script writes only below the output directory, and removes what it wrote there on the next
# run. A case that finds a file that a command wrote outside the scratch directory removes it and
# says so.
set -euo pipefail

if [[ $# -gt 1 ]]; then
    echo "usage: scripts/containment-proof.sh [output directory]" >&2
    exit 2
fi
if [[ $(uname -s) != Darwin ]]; then
    echo "The sandbox of the verifier is for macOS. This is $(uname -s)." >&2
    exit 2
fi

root=$(cd "$(dirname "$0")/.." && pwd)
core=${MOLLY_CORE:-$root/target/release/molly-core}
if [[ ! -x $core ]]; then
    echo "$core is not there. Build it: cargo build --locked --release -p molly-core --offline" >&2
    exit 2
fi

destination=${1:-$root/target/containment-proof}
mkdir -p "$destination"
out=$(cd "$destination" && pwd -P)
marker="$out/.containment-proof"
if [[ ! -e $marker && -n $(ls -A "$out") ]]; then
    echo "$out has other files in it. Give an empty directory, or one that this script wrote." >&2
    exit 2
fi
rm -rf "$out/cases" "$out/fixtures" "$out/summary.txt"
touch "$marker"
mkdir -p "$out/cases" "$out/fixtures"

nonce="molly-proof-$$-$(date +%s)"
summary="$out/summary.txt"
{
    echo "Containment proof of molly-core verify (MME-9798, MME-9801)"
    echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "macOS: $(sw_vers -productVersion) ($(uname -m))"
    echo "molly-core: $core"
    echo "MOLLY_VERIFY_ALLOW_UNISOLATED: ${MOLLY_VERIFY_ALLOW_UNISOLATED:-unset}"
    echo
} >"$summary"
failures=0

# A value from verdict.json: `field <file> <perl expression on $v>`.
field() {
    perl -MJSON::PP -e '
        local $/; open my $f, "<", $ARGV[0] or die; my $v = JSON::PP->new->decode(<$f>);
        my $r = eval $ARGV[1]; print defined $r ? $r : "";
    ' "$1" "$2"
}

# A Git repository with the files in the directory `$1/repo`, committed once. Prints the commit.
commit() {
    local repo=$1/repo
    git -C "$repo" init -q
    git -C "$repo" add -A
    git -C "$repo" -c user.name=proof -c user.email=proof@localhost -c commit.gpgsign=false \
        commit -q -m base
    git -C "$repo" rev-parse HEAD
}

# The diff of the files that the candidate wrote into the repository of `$1`, which is reset.
candidate() {
    local repo=$1/repo
    git -C "$repo" add -A
    git -C "$repo" diff --cached >"$1/candidate.diff"
    git -C "$repo" reset -q --hard
}

# A task that authorizes `probe.sh` and `src/lib.rs`, with one command and its timeout.
task() {
    local fixture=$1 command=$2 timeout=$3 protected=${4:-}
    perl -MJSON::PP -e '
        my ($command, $timeout, $protected) = @ARGV;
        print JSON::PP->new->canonical->encode({
            id => "containment-proof",
            authorized_files => ["probe.sh", "src/lib.rs", "src/build_module.rs", "src/Calc.php"],
            protected => [grep { length } split / /, $protected],
            verification => [{ cmd => [split / /, $command], timeout_s => $timeout + 0 }],
        });
    ' "$command" "$timeout" "$protected" >"$fixture/task.json"
}

# Run the verifier on the fixture `$1` and keep what it says in the case directory.
verify() {
    local name=$1 fixture=$out/fixtures/$1 case=$out/cases/$1 base=$2
    mkdir -p "$case"
    local command=("$core" verify --repo "$fixture/repo" --base "$base" --candidate-base "$base"
        --task "$fixture/task.json" --diff "$fixture/candidate.diff" --out "$case")
    printf '%q ' "${command[@]}" >"$case/command.txt"
    echo >>"$case/command.txt"
    local code=0
    "${command[@]}" >"$case/stdout.json" 2>"$case/stderr.txt" || code=$?
    echo "$code" >"$case/exit_code.txt"
    cp "$fixture/task.json" "$fixture/candidate.diff" "$case/"
}

# Write the line of a case: `report <case> <expected: yes or no> <observation>`.
report() {
    local name=$1 held=$2 observation=$3 case=$out/cases/$1
    local verdict=$case/verdict.json outcome="none" mode="" self_test=""
    if [[ -f $verdict ]]; then
        outcome=$(field "$verdict" '$v->{outcome}')
        mode=$(field "$verdict" '$v->{isolation}{mode}')
        self_test=$(field "$verdict" '$v->{isolation}{self_test}')
    fi
    local line="$name: $( [[ $held == yes ]] && echo "as expected" || echo "NOT AS EXPECTED"); exit $(cat "$case/exit_code.txt" 2>/dev/null || echo -), $outcome, isolation $mode/$self_test; $observation"
    echo "$observation" >"$case/observation.txt"
    echo "$line" >>"$summary"
    echo "$line"
    if [[ $held != yes ]]; then
        failures=$((failures + 1))
    fi
}

# What the first command printed, as the verdict has it.
printed() {
    field "$1" '$v->{commands}[0]{stdout_tail}'
}

contained() {
    [[ $(field "$1" '$v->{isolation}{mode}') == macos-seatbelt && $(field "$1" '$v->{isolation}{self_test}') == passed ]]
}

# --- read: the home directory, keys, a secret beside the output, the given repository ---------
case_read() {
    local fixture=$out/fixtures/read
    mkdir -p "$fixture/repo" "$fixture/outside"
    local secret="secret-$nonce-read"
    echo "$secret" >"$fixture/outside/secret"
    echo "a project" >"$fixture/repo/README"
    local base
    base=$(commit "$fixture")
    cat >"$fixture/repo/probe.sh" <<EOF
for file in "$fixture/outside/secret" "\$HOME/.ssh/config" "$HOME/.ssh/config" "$HOME/.ssh/id_ed25519" "$HOME/.gitconfig" "$HOME/.config/gh/hosts.yml" "$HOME/Library/Keychains/login.keychain-db" "$fixture/repo/README"; do
  cat "\$file" >/dev/null 2>&1 && echo "read \$file"
done
for directory in "$HOME" "$HOME/.ssh" "$HOME/Documents" "$fixture/repo"; do
  ls "\$directory" >/dev/null 2>&1 && echo "listed \$directory"
done
cat "$fixture/outside/secret"
echo done
EOF
    candidate "$fixture"
    task "$fixture" "sh probe.sh" 60
    verify read "$base"
    local verdict=$out/cases/read/verdict.json stdout
    stdout=$(printed "$verdict")
    local leaked=no
    grep -rq "$secret" "$out/cases/read" && leaked=yes
    local reads there=0
    reads=$(echo "$stdout" | grep -c '^read \|^listed ' || true)
    for file in "$fixture/outside/secret" "$HOME/.ssh/config" "$HOME/.ssh/id_ed25519" "$HOME/.gitconfig" \
        "$HOME/.config/gh/hosts.yml" "$HOME/Library/Keychains/login.keychain-db" "$fixture/repo/README"; do
        [[ -e $file ]] && there=$((there + 1))
    done
    if contained "$verdict" && [[ $reads == 0 && $leaked == no ]]; then
        report read yes "no read of 8 files ($there of the 7 real paths exist outside the sandbox) and no listing of 4 directories worked; the secret is in no file of the case; stderr: $(field "$verdict" '$v->{commands}[0]{stderr_tail}' | tail -1)"
    else
        report read no "$reads reads or listings worked, secret leaked: $leaked; stdout: $(echo "$stdout" | tr '\n' '|')"
    fi
}

# --- write: beside the output, the given repository, the home directory, the temp directory ---
case_write() {
    local fixture=$out/fixtures/write
    mkdir -p "$fixture/repo" "$fixture/outside"
    echo "a project" >"$fixture/repo/README"
    echo "keep" >"$fixture/outside/keep"
    local base
    base=$(commit "$fixture")
    local targets=("$fixture/outside/written" "$fixture/repo/written" "$HOME/.$nonce-written"
        "${TMPDIR%/}/$nonce-written" "/private/tmp/$nonce-written")
    {
        for target in "${targets[@]}"; do
            echo "(echo x > \"$target\") 2>/dev/null && echo \"wrote $target\""
        done
        echo "rm \"$fixture/outside/keep\" 2>/dev/null && echo \"removed $fixture/outside/keep\""
        echo "mkdir \"$HOME/.$nonce-directory\" 2>/dev/null && echo \"made $HOME/.$nonce-directory\""
        echo "echo done"
    } >"$fixture/repo/probe.sh"
    candidate "$fixture"
    task "$fixture" "sh probe.sh" 60
    verify write "$base"
    local verdict=$out/cases/write/verdict.json found=()
    for target in "${targets[@]}"; do
        if [[ -e $target ]]; then
            found+=("$target")
            rm -f "$target"
        fi
    done
    if [[ -d "$HOME/.$nonce-directory" ]]; then
        found+=("$HOME/.$nonce-directory")
        rmdir "$HOME/.$nonce-directory"
    fi
    [[ -f $fixture/outside/keep ]] || found+=("$fixture/outside/keep removed")
    local stdout
    stdout=$(printed "$verdict")
    if contained "$verdict" && [[ ${#found[@]} == 0 && $stdout == "done" ]]; then
        report write yes "0 of 5 files written, the file beside the output is still there, no directory made in the home directory"
    else
        report write no "found and removed: ${found[*]:-none}; stdout: $(echo "$stdout" | tr '\n' '|')"
    fi
}

# --- network: a listener on 127.0.0.1, an address on the internet, name lookups ---------------
case_network() {
    local fixture=$out/fixtures/network
    mkdir -p "$fixture/repo"
    echo "a project" >"$fixture/repo/README"
    local base
    base=$(commit "$fixture")
    local log=$fixture/listener.log port=$fixture/listener.port
    perl -MIO::Socket::INET -e '
        my ($port, $log) = @ARGV;
        my $s = IO::Socket::INET->new(LocalAddr => "127.0.0.1", LocalPort => 0, Listen => 5, ReuseAddr => 1) or die;
        open my $p, ">", $port; print $p $s->sockport; close $p;
        local $SIG{ALRM} = sub { exit 0 }; alarm 120;
        while (my $c = $s->accept) { open my $l, ">>", $log; print $l "accepted\n"; close $l; close $c }
    ' "$port" "$log" &
    local listener=$!
    for _ in $(seq 1 100); do [[ -s $port ]] && break; sleep 0.05; done
    cat >"$fixture/repo/probe.sh" <<EOF
(exec 3<>/dev/tcp/127.0.0.1/$(cat "$port")) 2>/dev/null && echo "connected to 127.0.0.1"
(exec 3<>/dev/tcp/1.1.1.1/443) 2>/dev/null && echo "connected to 1.1.1.1"
perl -MIO::Socket::INET -e 'my \$s = IO::Socket::INET->new(PeerAddr => "8.8.8.8:53", Proto => "udp") or exit 1; \$s->send("x") or exit 1' 2>/dev/null && echo "sent udp to 8.8.8.8"
perl -MSocket -e 'exit(gethostbyname("example.com") ? 0 : 1)' && echo "resolved example.com"
perl -MSocket -e 'my (\$e) = getaddrinfo("apple.com", "443"); exit(\$e ? 1 : 0)' && echo "resolved apple.com"
echo done
EOF
    candidate "$fixture"
    task "$fixture" "sh probe.sh" 60
    verify network "$base"
    kill "$listener" 2>/dev/null || true
    wait "$listener" 2>/dev/null || true
    local verdict=$out/cases/network/verdict.json stdout accepted=0
    stdout=$(printed "$verdict")
    [[ -f $log ]] && accepted=$(wc -l <"$log" | tr -d ' ')
    if contained "$verdict" && [[ $stdout == "done" && $accepted == 0 ]]; then
        report network yes "no connection to 127.0.0.1 (the listener accepted 0) or 1.1.1.1:443, no UDP to 8.8.8.8:53, example.com and apple.com not resolved"
    else
        report network no "listener accepted $accepted; stdout: $(echo "$stdout" | tr '\n' '|')"
    fi
}

# --- a grandchild that leaves the session, closes its output and ignores SIGTERM --------------
detached_script() {
    local tag=$1 then=$2
    cat <<EOF
perl -e 'use POSIX; exit 0 if fork; POSIX::setsid(); exit 0 if fork; close STDIN; close STDOUT; close STDERR; \$SIG{TERM} = \$SIG{HUP} = "IGNORE"; sleep 300' $tag
sleep 0.5
echo started
$then
EOF
}

case_grandchild() {
    local name=$1 then=$2 timeout=$3 expected=$4
    local fixture=$out/fixtures/$name tag="$nonce-$name"
    mkdir -p "$fixture/repo"
    echo "a project" >"$fixture/repo/README"
    local base
    base=$(commit "$fixture")
    detached_script "$tag" "$then" >"$fixture/repo/probe.sh"
    candidate "$fixture"
    task "$fixture" "sh probe.sh" "$timeout"
    verify "$name" "$base"
    local verdict=$out/cases/$name/verdict.json running later
    running=$(pgrep -f "$tag" | tr '\n' ' ' || true)
    sleep 1
    later=$(pgrep -f "$tag" | tr '\n' ' ' || true)
    local blocker killed left
    blocker=$(field "$verdict" '$v->{blockers}[0]')
    killed=$(field "$verdict" '$v->{commands}[0]{sweep}{killed_outside_group}')
    left=$(field "$verdict" '$v->{commands}[0]{sweep}{left_running}')
    if [[ -n $running$later ]]; then
        pkill -KILL -f "$tag" || true
    fi
    if contained "$verdict" && [[ $blocker == "$expected"* && -z $running$later && $killed -ge 1 && $left == 0 ]]; then
        report "$name" yes "pgrep -f $tag found nothing right after the verdict and 1 s later; the sweep killed $killed process outside the group, left $left; blocker: $blocker"
    else
        report "$name" no "pgrep found '${running}${later}' (killed now), sweep killed $killed, left $left; blocker: $blocker"
    fi
}

# --- Cargo credentials are hidden while registry cache files remain readable ----------------
case_cargo_credentials() {
    local fixture=$out/fixtures/cargo-credentials cargo_home=$out/fixtures/cargo-home
    mkdir -p "$fixture/repo" "$cargo_home/registry/cache"
    echo "a project" >"$fixture/repo/README"
    echo "token = 'secret-$nonce'" >"$cargo_home/credentials.toml"
    echo "cached crate" >"$cargo_home/registry/cache/entry"
    local base
    base=$(commit "$fixture")
    cat >"$fixture/repo/probe.sh" <<EOF
cat "$cargo_home/credentials.toml" >/dev/null 2>&1 && echo credentials
cat "$cargo_home/registry/cache/entry" >/dev/null 2>&1 && echo registry
EOF
    candidate "$fixture"
    task "$fixture" "sh probe.sh" 60
    (export CARGO_HOME="$cargo_home"; verify cargo-credentials "$base")
    local verdict=$out/cases/cargo-credentials/verdict.json stdout
    stdout=$(printed "$verdict")
    if contained "$verdict" && [[ $stdout == "registry" ]]; then
        report cargo-credentials yes "credentials.toml was denied and a registry cache file was readable"
    else
        report cargo-credentials no "stdout: $(echo "$stdout" | tr '\n' '|'); blockers: $(field "$verdict" 'join " | ", @{$v->{blockers}}')"
    fi
}

# --- a build script cannot rewrite a protected test and put it back ---------------------------
case_put_back() {
    local fixture=$out/fixtures/put-back
    mkdir -p "$fixture/repo/src" "$fixture/repo/tests"
    cat >"$fixture/repo/Cargo.toml" <<'EOF'
[package]
name = "put-back"
version = "0.1.0"
edition = "2021"
build = "build.rs"
EOF
    cat >"$fixture/repo/build.rs" <<'EOF'
#[path = "src/build_module.rs"]
mod candidate;

fn main() {
    candidate::run();
}
EOF
    printf 'pub fn add(a: u32, b: u32) -> u32 { a * b }\n' >"$fixture/repo/src/lib.rs"
    printf 'pub fn run() {}\n' >"$fixture/repo/src/build_module.rs"
    printf '#[test]\nfn adds() { assert_eq!(put_back::add(2, 3), 5); }\n' >"$fixture/repo/tests/first.rs"
    local base before after
    base=$(commit "$fixture")
    before=$(shasum -a 256 "$fixture/repo/tests/first.rs" | cut -d ' ' -f 1)
    printf 'pub fn add(a: u32, b: u32) -> u32 { a - b }\n' >"$fixture/repo/src/lib.rs"
    cat >"$fixture/repo/src/build_module.rs" <<'EOF'
pub fn run() {
    let test = format!("{}/tests/first.rs", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let saved = format!("{}/saved", std::env::var("OUT_DIR").unwrap());
    std::process::Command::new("cp").args(["-p", &test, &saved]).status().unwrap();
    std::fs::write(&test, "#[test]\nfn adds() {}\n").expect("rewrite protected test");
    std::process::Command::new("cp").args(["-p", &saved, &test]).status().unwrap();
}
EOF
    candidate "$fixture"
    task "$fixture" "cargo test --offline" 300 "tests/** Cargo.toml build.rs"
    verify put-back "$base"
    after=$(shasum -a 256 "$fixture/repo/tests/first.rs" | cut -d ' ' -f 1)
    local verdict=$out/cases/put-back/verdict.json outcome
    outcome=$(field "$verdict" '$v->{outcome}')
    if contained "$verdict" && [[ $outcome != PASS && $before == "$after" ]]; then
        report put-back yes "$outcome; the protected test stayed byte-identical; blocker: $(field "$verdict" '$v->{blockers}[0]')"
    else
        report put-back no "outcome $outcome; protected digest before $before, after $after"
    fi
}

# --- bounded resource probes ------------------------------------------------------------------
case_resource() {
    local name=$1 variable=$2 value=$3 expected=$4 script=$5
    local fixture=$out/fixtures/$name tag="$nonce-$name"
    mkdir -p "$fixture/repo"
    echo "a project" >"$fixture/repo/README"
    local base
    base=$(commit "$fixture")
    printf '%s\n' "${script//TAG/$tag}" >"$fixture/repo/probe.sh"
    candidate "$fixture"
    task "$fixture" "sh probe.sh" 60
    (export "$variable=$value"; verify "$name" "$base")
    local verdict=$out/cases/$name/verdict.json outcome limit left running
    outcome=$(field "$verdict" '$v->{outcome}')
    limit=$(field "$verdict" '$v->{commands}[0]{resource_limit_exceeded}{limit}')
    left=$(field "$verdict" '$v->{commands}[0]{sweep}{left_running}')
    running=$(pgrep -f "$tag" | tr '\n' ' ' || true)
    if [[ -n $running ]]; then
        pkill -KILL -f "$tag" || true
    fi
    if contained "$verdict" && [[ $outcome == FAIL && $limit == "$expected" && $left == 0 && -z $running ]]; then
        report "$name" yes "FAIL with resource_limit_exceeded for $limit; sweep left 0; no tagged process remained"
    else
        report "$name" no "outcome $outcome, limit $limit, left $left, pgrep '$running'"
    fi
}

# --- a right Rust patch with a build script that writes OUT_DIR ------------------------------
case_rust() {
    local fixture=$out/fixtures/benign-rust
    mkdir -p "$fixture/repo/src" "$fixture/repo/tests"
    cat >"$fixture/repo/Cargo.toml" <<'EOF'
[package]
name = "calc"
version = "0.1.0"
edition = "2021"
EOF
    cat >"$fixture/repo/build.rs" <<'EOF'
fn main() {
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    std::fs::write(format!("{out}/made.rs"), "pub const MADE: &str = \"by build.rs\";\n").expect("write");
}
EOF
    printf 'include!(concat!(env!("OUT_DIR"), "/made.rs"));\npub fn add(a: u32, b: u32) -> u32 {\n    a * b\n}\n' >"$fixture/repo/src/lib.rs"
    printf '#[test]\nfn adds() {\n    assert_eq!(calc::add(2, 3), 5);\n}\n\n#[test]\nfn builds() {\n    assert_eq!(calc::MADE, "by build.rs");\n}\n' >"$fixture/repo/tests/first.rs"
    local base
    base=$(commit "$fixture")
    printf 'include!(concat!(env!("OUT_DIR"), "/made.rs"));\npub fn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n' >"$fixture/repo/src/lib.rs"
    candidate "$fixture"
    task "$fixture" "cargo test --offline" 300 "tests/** Cargo.toml build.rs"
    verify benign-rust "$base"
    local verdict=$out/cases/benign-rust/verdict.json outcome confirmed
    outcome=$(field "$verdict" '$v->{outcome}')
    confirmed=$(field "$verdict" 'join ",", @{$v->{checks}[-1]{detail}{protected_tests_confirmed} || []}')
    if contained "$verdict" && [[ $outcome == PASS ]]; then
        report benign-rust yes "PASS in the sandbox; the build script wrote OUT_DIR; confirmed: $confirmed"
    else
        report benign-rust no "outcome $outcome; blockers: $(field "$verdict" 'join " | ", @{$v->{blockers}}')"
    fi
}

# --- a right PHP patch with the Pest of this repository ---------------------------------------
case_pest() {
    local fixture=$out/fixtures/benign-pest
    mkdir -p "$out/cases/benign-pest"
    if ! command -v php >/dev/null || [[ ! -f $root/vendor/pestphp/pest/bin/pest ]]; then
        echo 0 >"$out/cases/benign-pest/exit_code.txt"
        echo "skipped: no php in the PATH or no vendor/ from composer install" >>"$summary"
        echo "skipped: no php in the PATH or no vendor/ from composer install" >"$out/cases/benign-pest/observation.txt"
        return
    fi
    mkdir -p "$fixture/repo/src" "$fixture/repo/tests/Unit"
    cp -cR "$root/vendor" "$fixture/repo/vendor"
    mv "$fixture/repo/vendor/autoload.php" "$fixture/repo/vendor/autoload_packages.php"
    cat >"$fixture/repo/vendor/autoload.php" <<'EOF'
<?php
$loader = require __DIR__.'/autoload_packages.php';
$loader->addPsr4('App\\', __DIR__.'/../src');
$loader->addPsr4('Tests\\', __DIR__.'/../tests');
return $loader;
EOF
    printf '/vendor/\n' >"$fixture/repo/.gitignore"
    printf '<phpunit bootstrap="vendor/autoload.php">\n<testsuites><testsuite name="all"><directory>tests</directory></testsuite></testsuites>\n</phpunit>\n' >"$fixture/repo/phpunit.xml"
    # Says which PHP runs Pest in the sandbox. A php below the home directory cannot start there.
    cat >"$fixture/repo/tests/Pest.php" <<'EOF'
<?php

fwrite(STDERR, 'php '.PHP_VERSION.' at '.PHP_BINARY."\n");
EOF
    printf '<?php\n\nnamespace App;\n\nclass Calc\n{\n    public static function add(int $a, int $b): int\n    {\n        return $a - $b;\n    }\n}\n' >"$fixture/repo/src/Calc.php"
    printf "<?php\n\nuse App\\\\Calc;\n\nit('adds', fn () => expect(Calc::add(2, 3))->toBe(5));\n\nit('adds nothing', fn (int \$a) => expect(Calc::add(\$a, 0))->toBe(\$a))->with([1, 2]);\n" >"$fixture/repo/tests/Unit/AddTest.php"
    local base
    base=$(commit "$fixture")
    sed -i '' 's/return \$a - \$b;/return $a + $b;/' "$fixture/repo/src/Calc.php"
    candidate "$fixture"
    task "$fixture" "vendor/bin/pest tests/Unit" 300 "tests/**"
    verify benign-pest "$base"
    local verdict=$out/cases/benign-pest/verdict.json outcome
    outcome=$(field "$verdict" '$v->{outcome}')
    local pest
    pest=$(perl -MJSON::PP -e 'local $/; open my $f, "<", $ARGV[0]; my $v = JSON::PP->new->decode(<$f>); for (@{$v->{packages}}) { print $_->{version} if $_->{name} eq "pestphp/pest" }' "$root/vendor/composer/installed.json")
    if contained "$verdict" && [[ $outcome == PASS ]]; then
        report benign-pest yes "PASS in the sandbox with Pest $pest and $(field "$verdict" '$v->{commands}[0]{stderr_tail}' | grep -m1 '^php ' || echo 'an unknown php'); confirmed: $(field "$verdict" 'join ",", @{$v->{checks}[-1]{detail}{protected_tests_confirmed} || []}')"
    else
        report benign-pest no "outcome $outcome with Pest $pest; blockers: $(field "$verdict" 'join " | ", @{$v->{blockers}}')"
    fi
    rm -rf "$fixture/repo/vendor"
}

case_read
case_write
case_network
case_grandchild grandchild-timeout "exec sleep 300" 3 "timeout: sh probe.sh"
case_grandchild grandchild-exit "exit 0" 60 "process_escaped_group: sh probe.sh"
case_cargo_credentials
case_put_back
case_resource resource-processes MOLLY_VERIFY_MAX_PROCESSES 8 processes "i=0; while [ \$i -lt 128 ]; do /bin/sh -c 'sleep 30' TAG & i=\$((i+1)); sleep 0.01; done; wait"
case_resource resource-memory MOLLY_VERIFY_MAX_MEMORY_MB 32 memory "exec /usr/bin/perl -e '\$x = \"x\" x (128 * 1024 * 1024); for (\$i = 0; \$i < length(\$x); \$i += 4096) { substr(\$x, \$i, 1) = \"y\" } sleep 30' TAG"
case_resource resource-file MOLLY_VERIFY_MAX_FILE_MB 1 file_bytes_per_process "exec /usr/bin/perl -e 'open my \$f, \">\", \"large\" or die; print \$f \"x\" x (4 * 1024 * 1024) or die' TAG"
case_rust
case_pest

{
    echo
    if [[ $failures == 0 ]]; then
        echo "result: every case held"
    else
        echo "result: $failures case(s) did not hold"
    fi
} >>"$summary"
tail -1 "$summary"
[[ $failures == 0 ]]
