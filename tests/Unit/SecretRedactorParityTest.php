<?php

use Sifrious\Molly\Redaction\SecretRedactor;

/*
 * The Rust port in crates/molly-redaction reads the same expected.json, so a change to
 * SecretRedactor or to cases.json that is not regenerated into the corpus fails here and in
 * cargo test. Regenerate with: php scripts/parity/redaction.php --write
 *
 * Each case builds its own environment, then the real one is put back.
 */
function parityWorkspace(?array $workspace): ?string
{
    if ($workspace === null) {
        return null;
    }

    // "encoding": "latin1" writes each character up to U+00FF as that one byte.
    if (($workspace['encoding'] ?? null) === 'latin1') {
        $workspace['content'] = mb_convert_encoding($workspace['content'], 'ISO-8859-1', 'UTF-8');
    }

    $path = sys_get_temp_dir().'/molly-pest-parity-'.bin2hex(random_bytes(6));
    mkdir($path);

    match ($workspace['kind']) {
        'file' => file_put_contents($path.'/.env', $workspace['content']),
        'directory' => mkdir($path.'/.env'),
        'symlink' => (function () use ($path, $workspace): void {
            file_put_contents($path.'/target.env', $workspace['content']);
            symlink($path.'/target.env', $path.'/.env');
        })(),
        default => null,
    };

    return $path;
}

function parityRemove(string $path): void
{
    if (is_link($path) || is_file($path)) {
        unlink($path);

        return;
    }

    foreach (scandir($path) ?: [] as $entry) {
        if ($entry !== '.' && $entry !== '..') {
            parityRemove($path.'/'.$entry);
        }
    }

    rmdir($path);
}

it('redacts every case in the Rust parity corpus the way the corpus records', function () {
    $root = dirname(__DIR__, 2);
    $dir = $root.'/resources/parity/redaction';
    $manifest = json_decode((string) file_get_contents($dir.'/expected.json'), true, flags: JSON_THROW_ON_ERROR);

    expect($manifest['source_sha256'])
        ->toBe(hash_file('sha256', $root.'/src/Redaction/SecretRedactor.php'))
        ->and($manifest['cases_sha256'])->toBe(hash_file('sha256', $dir.'/cases.json'))
        ->and($manifest['cases'])->not->toBeEmpty();

    $realProcess = getenv();
    $realEnv = $_ENV;
    $realServer = $_SERVER;
    $redactor = new SecretRedactor;

    try {
        foreach ($manifest['cases'] as $case) {
            foreach (array_keys(getenv()) as $name) {
                putenv((string) $name);
            }
            foreach ($case['process'] as [$name, $value]) {
                putenv($name.'='.$value);
            }
            $_ENV = [];
            foreach ($case['env'] as [$name, $value]) {
                $_ENV[$name] = $value;
            }
            $_SERVER = [];
            foreach ($case['server'] as [$name, $value]) {
                $_SERVER[$name] = $value;
            }

            $workspace = parityWorkspace($case['workspace']);

            try {
                $actual = match ($case['mode']) {
                    'text' => $redactor->text($case['input'], $workspace),
                    'value' => $redactor->value($case['input'], $workspace),
                    'settings' => $redactor->settings($case['input'], $workspace),
                };
            } finally {
                if ($workspace !== null) {
                    parityRemove($workspace);
                }
            }

            expect(json_encode($actual))->toBe(json_encode($case['expected']), $case['name']);
        }
    } finally {
        foreach (array_keys(getenv()) as $name) {
            putenv((string) $name);
        }
        foreach ($realProcess as $name => $value) {
            putenv($name.'='.$value);
        }
        $_ENV = $realEnv;
        $_SERVER = $realServer;
    }
});

it('keeps cases the Rust port must refuse, and every kind of workspace', function () {
    $manifest = json_decode((string) file_get_contents(dirname(__DIR__, 2).'/resources/parity/redaction/expected.json'), true, flags: JSON_THROW_ON_ERROR);
    $cases = collect($manifest['cases']);

    expect($cases->where('rust', 'unsupported')->count())->toBeGreaterThanOrEqual(3)
        ->and($cases->pluck('mode')->unique()->sort()->values()->all())->toBe(['settings', 'text', 'value'])
        ->and($cases->pluck('workspace.kind')->filter()->unique()->sort()->values()->all())->toBe(['directory', 'file', 'missing', 'symlink']);
});
