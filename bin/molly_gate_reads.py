"""What the checks of molly-gate-checks read, from Git and from the list of codenames, and how they
print a finding or a failure. The rules are in molly-gate-checks."""
import functools
import json
import os
import re
import subprocess
import sys
from pathlib import Path

SOURCES = {
    'molly-codename-leak': 'https://github.com/sifrious/molly/pull/188#issuecomment-7475225225',
    'molly-closes-instead-of-refs': 'https://github.com/sifrious/molly/pull/214#issuecomment-7541214984 and https://github.com/sifrious/molly/pull/195#issuecomment-7540177990',
    'molly-production-change-without-test': 'https://github.com/sifrious/molly/pull/208#issuecomment-7542186605',
}

# What Git gives to a pre-push hook for each ref: <local ref> <local id> <remote ref> <remote id>.
PUSHED_REF = re.compile(r'[^ ]+ (?P<id>[0-9a-f]{40,64}) (?P<name>[^ ]+) [^ ]+')


def git(*args, text=True, stdin=None):
    env = {k: v for k, v in os.environ.items() if not k.startswith('GIT_') or k in ('GIT_SSH_COMMAND',)}
    # A push sends the object itself and not its replacement in refs/replace.
    env['GIT_NO_REPLACE_OBJECTS'] = '1'
    result = subprocess.run(['git', *args], capture_output=True, text=text, env=env, input=stdin)
    if result.returncode != 0:
        fail(f"git {' '.join(args)} failed: {result.stderr.strip()}")
    return result.stdout


def fail(message):
    # A line can hold the name of a ref or of a file.
    lines = [hide_path()(line) for line in str(message).split('\n')]
    print('molly-gate-checks: ' + '\n'.join(lines), file=sys.stderr)
    sys.exit(2)


@functools.lru_cache(maxsize=1)
def hide_path():
    return redactor()


def report(path, line, rule, text):
    """Print one finding. A path that holds a codename is replaced, whatever rule found it."""
    print(f'{hide_path()(path)}:{line}: [{rule}] {text}')
    print(f'    source: {SOURCES[rule]}')


def split_range(value):
    if '..' not in value:
        fail(f'--range must look like origin/main..HEAD, got {value}')
    base, _, head = value.partition('..')
    return base, head or 'HEAD'


def load_codenames():
    """The patterns of the list. A ValueError says why there are none."""
    override = os.environ.get('MOLLY_SCRUB_MAP')
    path = Path(override).expanduser() if override else Path.home() / '.config/molly/linear-scrub.json'
    if not path.is_file():
        raise ValueError(f'codename list not found at {path}. Create it, or set MOLLY_SCRUB_MAP to a file that holds {{}} on purpose. The check does not pass without a list.')
    try:
        data = json.loads(path.read_text())
    except (OSError, ValueError) as error:
        raise ValueError(f'cannot read codename list {path}: {error}')
    if isinstance(data, dict):
        words = list(data.keys())
    elif isinstance(data, list):
        words = [w for w in data if isinstance(w, str)]
    else:
        raise ValueError(f'codename list {path} must be a JSON object or array')
    words = [w.strip() for w in words if isinstance(w, str) and w.strip()]
    return [re.compile(re.escape(w), re.IGNORECASE | re.ASCII) for w in words]


def redactor():
    """Return a function that hides a path containing a codename. Without a list it changes nothing.

    A finding names a file by path. The path itself can hold the codename, so it is replaced
    by a placeholder with the entry number, in the same way the matched word is never printed.
    """
    try:
        patterns = load_codenames()
    except ValueError:
        patterns = []

    def hide(path):
        index = first_hit(patterns, path) if patterns else None
        return f'<path withheld: contains codename #{index} of the list>' if index is not None else path

    return hide


def first_hit(patterns, text):
    for index, pattern in enumerate(patterns, start=1):
        if pattern.search(text):
            return index
    return None


def line_hits(patterns, text):
    """Every line of a text that holds an entry of the list, as (line number, entry number)."""
    hits = {}
    for index, pattern in enumerate(patterns, start=1):
        for match in pattern.finditer(text):
            line = text.count('\n', 0, match.start()) + 1
            hits.setdefault(line, index)
    return sorted(hits.items())


def parts_of(kind, oid, text):
    """Yield (what it is, text) for each header of a commit or tag object, and for its message."""
    headers, _, message = text.partition('\n\n')
    for header in re.split(r'\n(?! )', headers):
        # A line that begins with a space belongs to the header before it.
        name = header.split(' ', 1)[0]
        yield f'{name} of {kind} {oid[:12]}', header
    yield f'{kind} message', message


def files_of(commit):
    """Yield (path, object id) for every file that a commit adds or changes. A merge has only the
    files that are not as in one of its parents. A submodule has a path here and no object."""
    fields = git('diff-tree', '--root', '-r', '-c', '-z', '--raw', '--no-renames', '--no-commit-id', commit, text=False).split(b'\0')
    for entry, path in zip(fields[::2], fields[1::2]):
        # One colon for each parent, then a mode and an id for each parent and for the commit.
        values = entry.decode().lstrip(':').split(' ')
        parents = len(values) // 2 - 1
        mode, name = values[parents], values[2 * parents + 1]
        if mode != '000000':
            yield path.decode(errors='replace'), None if mode == '160000' else name


def contents(ids):
    """The text of objects as Git stores them, by object id."""
    ids = list(dict.fromkeys(ids))
    stdin = ''.join(f'{oid}\n' for oid in ids).encode()
    output = git('cat-file', '--batch', text=False, stdin=stdin)
    texts = {}
    index = 0
    while index < len(output):
        newline = output.index(b'\n', index)
        header = output[index:newline].decode().split()
        index = newline + 1
        if len(header) != 3:
            fail(f"git cannot read an object of the range: {' '.join(header)}")
        oid, _type, size = header
        size = int(size)
        data = output[index:index + size]
        index += size
        if index < len(output) and output[index:index + 1] == b'\n':
            index += 1
        texts[oid] = data.decode(errors='replace')
    return texts


def added_lines(base, head):
    """Yield (path, line number, text) for every added line of base...head."""
    diff = git('-c', 'core.quotepath=off', 'diff', '--no-color', '--unified=0', '--no-ext-diff', '--src-prefix=a/', '--dst-prefix=b/', f'{base}...{head}')
    path = None
    number = 0
    for line in diff.splitlines():
        if line.startswith('+++ '):
            path = line[6:] if line.startswith('+++ b/') else None
        elif line.startswith('@@'):
            match = re.search(r'\+(\d+)', line)
            number = int(match.group(1)) if match else 0
        elif line.startswith('+') and path:
            yield path, number, line[1:]
            number += 1


def pushed_refs(text):
    """For the name of each ref at the remote, the local object id that leads to it.

    A deletion publishes nothing and has an id of zeros.
    """
    if not text:
        return {}
    refs = {}
    for number, line in enumerate(text.removesuffix('\n').split('\n'), start=1):
        match = PUSHED_REF.fullmatch(line)
        if match is None:
            raise ValueError(f'line {number} of standard input is not <local ref> <local id> <remote ref> <remote id>')
        oid = match.group('id')
        if not oid.strip('0'):
            continue
        refs[match.group('name')] = oid
    return refs


def require_commits(ids):
    """The commit that each id leads to. Stop at an id that leads to none: a file, a folder, or nothing that Git has."""
    commits = []
    stdin = ''.join(f'{oid}^{{}}\n' for oid in ids)
    output = git('cat-file', '--batch-check=%(objecttype) %(objectname)', stdin=stdin)
    for oid, line in zip(ids, output.splitlines()):
        kind, _, commit = line.partition(' ')
        if kind != 'commit':
            fail(f'{oid[:12]} is not a commit or a tag of a commit, so this check cannot read what it publishes. Push a commit, or a tag of a commit.')
        commits.append(commit)
    return commits


def published(base, head, refs):
    """Yield (label, what it is, text) for every text that the commits of a range and the refs of a push bring."""
    require_commits(refs.values())
    commits = git('rev-list', '--reverse', f'{base}..{head}', *refs.values()).split()
    tags = git('rev-list', '--objects', '--no-object-names', '--filter=object:type=tag', '--filter-provided-objects', f'{base}..{head}', *refs.values()).split()
    names = {}
    files = {}
    for commit in commits:
        for path, blob in files_of(commit):
            names.setdefault(path, commit)
            if blob is not None:
                files.setdefault((path, blob), commit)
    texts = contents([*commits, *tags, *(blob for _, blob in files)])
    for name, oid in refs.items():
        yield name, f'name of the pushed ref for {oid[:12]}', name
    for kind, items in (('commit', commits), ('tag', tags)):
        for oid in items:
            for what, text in parts_of(kind, oid, texts[oid]):
                yield f'{kind} {oid[:12]}', what, text
    for path, commit in names.items():
        yield path, f'file name in commit {commit[:12]}', path
    for (path, blob), commit in files.items():
        yield path, f'line in commit {commit[:12]}', texts[blob]
