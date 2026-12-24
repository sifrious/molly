#!/usr/bin/env bash
#
# Builds the fixture directories the Clever parity checks measure.
#
#   scripts/parity/clever-fixtures.sh <output-dir>
#
# <output-dir> must not exist or must be empty, and must not be inside a git work tree, because
# the `not-a-repo` fixture has to stay outside every repository. Every commit has a fixed author,
# committer and date, and git reads no global or system configuration, so two runs produce the
# same commit hashes and the same files.
#
# Fixtures (each is a directory under <output-dir>):
#   normal          Several authors, churn, lonely files, welded call sites, a merge commit, a
#                   deleted file, a symlink, uncommitted and untracked changes.
#   renamed         Files moved with git mv, so history lists the old and the new paths.
#   binary          A committed .php file with NUL bytes, a PNG, and a readable file.
#   empty-repo      `git init` with no commit. Source files exist, history does not.
#   not-a-repo      Source files, no repository.
#   bare-dir        An empty directory: none of the configured paths exist.
#   single-commit   One commit.
#   shallow         A depth-3 clone of `normal`.
#   monorepo        A repository whose Laravel application is the backend/ subdirectory.
#   non-utf8-path   History that lists a file name with a latin-1 byte. The file is not on disk.
#   unicode         A non-ASCII file name and author name.

set -euo pipefail

if [ "$#" -ne 1 ]; then
    echo "Usage: $0 <output-dir>" >&2
    exit 2
fi

out="$1"

if [ -e "$out" ] && [ -n "$(ls -A "$out")" ]; then
    echo "$out is not empty." >&2
    exit 2
fi

mkdir -p "$out"
out="$(cd "$out" && pwd -P)"

if git -C "$out" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    echo "$out is inside a git work tree. Choose a directory outside every repository." >&2
    exit 2
fi

export GIT_CONFIG_GLOBAL=/dev/null
export GIT_CONFIG_NOSYSTEM=1
export GIT_TERMINAL_PROMPT=0
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX GIT_COMMON_DIR GIT_OBJECT_DIRECTORY

g() {
    git -c core.autocrlf=false -c core.fileMode=true -c commit.gpgsign=false -c init.defaultBranch=main "$@"
}

init() {
    mkdir -p "$1"
    g -C "$1" init --quiet --template= -b main
}

# commit <repo> <author> <date> <message>
commit() {
    local repo="$1" author="$2" date="$3" message="$4"
    local email
    email="$(printf '%s' "$author" | tr '[:upper:] ' '[:lower:].')@example.invalid"
    g -C "$repo" add -A
    GIT_AUTHOR_NAME="$author" GIT_AUTHOR_EMAIL="$email" GIT_AUTHOR_DATE="$date +0000" \
    GIT_COMMITTER_NAME="$author" GIT_COMMITTER_EMAIL="$email" GIT_COMMITTER_DATE="$date +0000" \
        g -C "$repo" commit --quiet --no-verify --allow-empty -m "$message"
}

# php_class <path> <class> <methods> [extra line]
php_class() {
    local path="$1" class="$2" methods="$3" extra="${4:-}"
    mkdir -p "$(dirname "$path")"
    {
        printf '<?php\n\nnamespace App;\n\n'
        [ -n "$extra" ] && printf '%s\n\n' "$extra"
        printf 'class %s\n{\n' "$class"
        local i
        for i in $(seq 1 "$methods"); do
            printf '    public function method%s(): int\n    {\n        return %s;\n    }\n\n' "$i" "$i"
        done
        printf '}\n'
    } >"$path"
}

# ---------------------------------------------------------------- normal
repo="$out/normal"
init "$repo"
mkdir -p "$repo/app/Models" "$repo/app/Http/Controllers" "$repo/app/Support" "$repo/app/Services" \
    "$repo/app/Views" "$repo/app/.hidden" "$repo/app/cache" "$repo/routes" "$repo/config" \
    "$repo/bootstrap" "$repo/resources/js" "$repo/vendor" "$repo/storage"

php_class "$repo/app/Models/Invoice.php" Invoice 12
php_class "$repo/app/Http/Controllers/InvoiceController.php" InvoiceController 8 'use App\Models\Invoice;'
php_class "$repo/app/Support/Clock.php" Clock 6
php_class "$repo/app/Support/Tiny.php" Tiny 1
php_class "$repo/app/Removed.php" Removed 10
php_class "$repo/app/Upper.PHP" Upper 3
php_class "$repo/app/cache/Cached.php" Cached 3
php_class "$repo/app/.hidden/Secret.php" Secret 3
php_class "$repo/vendor/Ignored.php" Ignored 3
php_class "$repo/storage/Ignored.php" Ignored 3
printf 'all: build\n' >"$repo/app/Makefile"
printf '<?php\n\n$routes = [];\n' >"$repo/routes/web.php"
printf '<?php\n\nreturn [\n    "name" => "Parity",\n];\n' >"$repo/config/app.php"
printf '{\n    "a": 1\n}\n' >"$repo/config/data.json"
printf '<?php\n\nreturn 1;\n' >"$repo/bootstrap/app.php"
printf 'const a = 1;\n// comment\n\nconst b = 2; /* block */\n' >"$repo/resources/js/app.js"
printf 'body { color: red; }\n/* note */\n' >"$repo/resources/js/styles.css"
printf '{{-- blade comment --}}\n<div>{{ $x }}</div>\n<!-- html -->\n' >"$repo/app/Views/page.blade.php"
printf '<?php\r\n\r\n// crlf\r\n$a = 1;\r\n' >"$repo/app/Crlf.php"
printf '<?php\n\nclass Name_With_Space {}\n' >"$repo/app/Name With Space.php"
ln -s Support/Clock.php "$repo/app/link.php"
commit "$repo" Ada 2025-01-02T10:00:00 'Start the application'

php_class "$repo/app/Services/Billing.php" Billing 5 'use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\Http as Client;
use Illuminate\Support\Facades\{Mail, Log as Logger};
use Some\Other\Facades\Special;'
cat >>"$repo/app/Services/Billing.php" <<'PHP'

// new Commented(); Foo::commented();
function weld()
{
    $a = new Invoice();
    $b = new \App\Leading();
    $c = new static();
    $d = new $name();
    $e = new App\Models\Qualified(1) . new  Two(2);
    Cache::get('x'); Client::get('y'); Mail::to('z'); Logger::info('i'); Special::go(); DB::table('t');
    Invoice::query(); self::local(); static::late(); parent::up(); Invoice::where('a', 1)->first();
    foo_bar::lower(); Foo::Bar_9(); renew Thing(1); XFoo::bar();
    $s = "Heredoc::inside(" . 'new InString(';
}
PHP
commit "$repo" Grace 2025-01-05T09:30:00 'Add billing'

printf '\n// touch\n' >>"$repo/app/Support/Clock.php"
commit "$repo" Grace 2025-02-01T12:00:00 'Change the clock'
printf '\n// touch again\n' >>"$repo/app/Support/Clock.php"
printf '\n// touch\n' >>"$repo/app/Http/Controllers/InvoiceController.php"
commit "$repo" Ada 2025-02-10T12:00:00 'Change the clock and controller'
printf '\n// third\n' >>"$repo/app/Support/Clock.php"
printf '\n// invoice\n' >>"$repo/app/Models/Invoice.php"
printf '\n// invoice 2\n' >>"$repo/app/Models/Invoice.php"
commit "$repo" Ada 2025-03-01T12:00:00 'Touch the invoice and clock'
printf '\n// old\n' >>"$repo/app/Removed.php"
commit "$repo" Ada 2025-03-02T12:00:00 'Touch a file that is later deleted'

g -C "$repo" checkout --quiet -b feature
php_class "$repo/app/Feature.php" Feature 9
commit "$repo" Linus 2025-03-05T12:00:00 'Add a feature on a branch'
g -C "$repo" checkout --quiet main
printf '\n// main side\n' >>"$repo/app/Models/Invoice.php"
commit "$repo" Ada 2025-03-06T12:00:00 'Change main while the feature is open'
GIT_AUTHOR_NAME=Ada GIT_AUTHOR_EMAIL=ada@example.invalid GIT_AUTHOR_DATE='2025-03-07T12:00:00 +0000' \
GIT_COMMITTER_NAME=Ada GIT_COMMITTER_EMAIL=ada@example.invalid GIT_COMMITTER_DATE='2025-03-07T12:00:00 +0000' \
    g -C "$repo" merge --quiet --no-ff --no-verify -m 'Merge the feature' feature

# Working tree changes after the last commit.
rm "$repo/app/Removed.php"
printf '\n// dirty\n' >>"$repo/app/Support/Clock.php"
php_class "$repo/app/Untracked.php" Untracked 4

# ---------------------------------------------------------------- shallow
g clone --quiet --depth 3 --no-local "file://$repo" "$out/shallow"

# ---------------------------------------------------------------- renamed
repo="$out/renamed"
init "$repo"
php_class "$repo/app/OldName.php" OldName 15
php_class "$repo/app/Stays.php" Stays 15
commit "$repo" Ada 2025-01-02T10:00:00 'Add files'
mkdir -p "$repo/app/Moved"
g -C "$repo" mv app/OldName.php app/Moved/NewName.php
commit "$repo" Grace 2025-01-03T10:00:00 'Move a file'
printf '\n// after move\n' >>"$repo/app/Moved/NewName.php"
commit "$repo" Grace 2025-01-04T10:00:00 'Edit the moved file'
g -C "$repo" mv app/Stays.php app/Stays2.php
printf '\n// edit while moving\n' >>"$repo/app/Stays2.php"
commit "$repo" Ada 2025-01-05T10:00:00 'Move and edit in one commit'

# ---------------------------------------------------------------- binary
repo="$out/binary"
init "$repo"
mkdir -p "$repo/app" "$repo/resources/js"
printf '<?php\0\0\0 binary\n' >"$repo/app/Blob.php"
printf '\211PNG\r\n\032\n\0\0\0\rIHDR' >"$repo/resources/js/logo.png"
php_class "$repo/app/Readable.php" Readable 12
{ head -c 2000 /dev/zero | tr '\0' 'a'; printf '\0tail\n'; } >"$repo/app/LateNul.php"
commit "$repo" Ada 2025-01-02T10:00:00 'Add binary and readable files'
printf '\0' >>"$repo/app/Blob.php"
commit "$repo" Grace 2025-01-03T10:00:00 'Touch the binary file'

# ---------------------------------------------------------------- empty-repo
repo="$out/empty-repo"
init "$repo"
php_class "$repo/app/Waiting.php" Waiting 12 'use Illuminate\Support\Facades\Cache;'

# ---------------------------------------------------------------- not-a-repo
repo="$out/not-a-repo"
mkdir -p "$repo"
php_class "$repo/app/Loose.php" Loose 12
printf '<?php\n\n$x = new Thing(1);\nCache::get("a");\n' >"$repo/app/Welded.php"

# ---------------------------------------------------------------- bare-dir
mkdir -p "$out/bare-dir"

# ---------------------------------------------------------------- single-commit
repo="$out/single-commit"
init "$repo"
php_class "$repo/app/Only.php" Only 12
commit "$repo" Ada 2025-01-02T10:00:00 'Only commit'

# ---------------------------------------------------------------- monorepo
repo="$out/monorepo"
init "$repo"
php_class "$repo/backend/app/Inside.php" Inside 12
php_class "$repo/backend/app/Shared.php" Shared 12
php_class "$repo/tools/Outside.php" Outside 12
commit "$repo" Ada 2025-01-02T10:00:00 'Start the monorepo'
printf '\n// inside\n' >>"$repo/backend/app/Inside.php"
printf '\n// outside\n' >>"$repo/tools/Outside.php"
commit "$repo" Grace 2025-01-03T10:00:00 'Change both sides'
printf '\n// shared\n' >>"$repo/backend/app/Shared.php"
commit "$repo" Ada 2025-01-04T10:00:00 'Change shared'

# ---------------------------------------------------------------- non-utf8-path
# APFS refuses a file name that is not valid UTF-8, so the commit is built with git plumbing and
# the file never exists in the working tree.
repo="$out/non-utf8-path"
init "$repo"
mkdir -p "$repo/app"
php_class "$repo/app/Fine.php" Fine 12
commit "$repo" Ada 2025-01-02T10:00:00 'Add a normal file'
blob="$(printf '<?php\n\n$a = 1;\n' | g -C "$repo" hash-object -w --stdin)"
path="$(printf 'app/caf\351.php')"
g -C "$repo" update-index --add --cacheinfo "100644,$blob,$path"
tree="$(g -C "$repo" write-tree)"
parent="$(g -C "$repo" rev-parse HEAD)"
commit_id="$(GIT_AUTHOR_NAME=Grace GIT_AUTHOR_EMAIL=grace@example.invalid GIT_AUTHOR_DATE='2025-01-03T10:00:00 +0000' \
    GIT_COMMITTER_NAME=Grace GIT_COMMITTER_EMAIL=grace@example.invalid GIT_COMMITTER_DATE='2025-01-03T10:00:00 +0000' \
    g -C "$repo" commit-tree -p "$parent" -m 'Add a latin-1 path' "$tree")"
g -C "$repo" update-ref refs/heads/main "$commit_id"
g -C "$repo" reset --quiet --mixed HEAD
rm -f "$repo/app/$(printf 'caf\351').php" 2>/dev/null || true

# ---------------------------------------------------------------- unicode
repo="$out/unicode"
init "$repo"
mkdir -p "$repo/app"
php_class "$repo/app/Café.php" Cafe 12 'use Illuminate\Support\Facades\Cache;'
php_class "$repo/app/日本語.php" Nihongo 12
printf '<?php\n\n$s = "naïve ✓ / slash";\n' >"$repo/app/Text.php"
commit "$repo" 'Zoë Müller' 2025-01-02T10:00:00 'Add unicode files'
printf '\n// more\n' >>"$repo/app/Café.php"
commit "$repo" 'Zoë Müller' 2025-01-03T10:00:00 'Touch the unicode file'

echo "Built the Clever parity fixtures in $out"
