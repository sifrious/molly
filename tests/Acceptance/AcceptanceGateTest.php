<?php

/*
 * Negative controls for bin/molly-acceptance-gate (MME-5885 M11.6 to M11.10).
 *
 * Each test builds a complete, passing evidence set for the frozen manifest,
 * checks that the gate accepts it, breaks one thing, checks that the gate rejects
 * the right subcase with the right reason code, then restores and checks that
 * the gate accepts again.
 */

use Symfony\Component\Process\Process;

const GATE_COMMIT = 'bef10d0cce9bd39f51b94d719518c280dbbe0143';
const GATE_BUILT_AT = '2026-09-27T12:00:00Z';
const GATE_RECORDED_AT = '2026-09-27T13:00:00Z';

function gateRoot(): string
{
    return dirname(__DIR__, 2);
}

function gateManifest(): array
{
    return json_decode(file_get_contents(gateRoot().'/docs/acceptance/manifest.json'), true, 512, JSON_THROW_ON_ERROR);
}

function gateWriteJson(string $path, array $data): void
{
    file_put_contents($path, json_encode($data, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)."\n");
}

function gateRemoveTree(string $dir): void
{
    if (! is_dir($dir)) {
        return;
    }
    $items = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($dir, FilesystemIterator::SKIP_DOTS), RecursiveIteratorIterator::CHILD_FIRST);
    foreach ($items as $item) {
        $item->isDir() && ! $item->isLink() ? rmdir($item->getPathname()) : unlink($item->getPathname());
    }
    rmdir($dir);
}

/**
 * Build a one-commit repository and package it with bin/molly-candidate.
 *
 * @return string Path of the candidate.json the builder wrote.
 */
function gateBuiltCandidate(string $dir): string
{
    mkdir($dir.'/repo', 0755, true);
    file_put_contents($dir.'/repo/composer.json', json_encode(['name' => 'sifrious/molly', 'type' => 'library'])."\n");
    foreach ([['init', '-q'], ['add', '-A'], ['commit', '-q', '-m', 'Fixture']] as $args) {
        (new Process(['git', '-c', 'user.name=Molly Test', '-c', 'user.email=molly@example.test', '-c', 'commit.gpgsign=false', ...$args], $dir.'/repo'))->mustRun();
    }
    (new Process(['bash', gateRoot().'/bin/molly-candidate', 'HEAD', '0.2.0-RC1', '--out', $dir.'/built', '--repo', $dir.'/repo'], null, ['PHP_BINARY' => PHP_BINARY]))->mustRun();

    return $dir.'/built/candidate.json';
}

/**
 * Write a candidate and a complete evidence set where every manifest subcase passes.
 * Pass the candidate.json of a built candidate to copy that candidate and its artifact
 * in place of the fixture zip.
 *
 * @return array{root: string, manifest: string, candidate: string, evidence: string}
 */
function gateFixture(?string $built = null): array
{
    $root = sys_get_temp_dir().'/molly-gate-'.bin2hex(random_bytes(6));
    mkdir($root.'/candidate', 0755, true);
    mkdir($root.'/evidence', 0755, true);

    if ($built === null) {
        // bin/molly-candidate writes the commit into composer.json inside the zip, and the gate reads it back.
        $artifact = 'sifrious-molly-'.substr(GATE_COMMIT, 0, 8).'.zip';
        $zip = new ZipArchive;
        $zip->open($root.'/candidate/'.$artifact, ZipArchive::CREATE);
        $zip->addFromString('composer.json', json_encode(['name' => 'sifrious/molly', 'extra' => ['molly-candidate' => ['commit' => GATE_COMMIT]]])."\n");
        $zip->close();
        $candidate = [
            'schema' => 'molly.acceptance-candidate/1',
            'commit' => GATE_COMMIT,
            'version' => '0.2.0-RC1',
            'artifact' => $artifact,
            'sha256' => hash_file('sha256', $root.'/candidate/'.$artifact),
            'built_at' => GATE_BUILT_AT,
            'builder' => ['script' => 'bin/molly-candidate'],
        ];
        gateWriteJson($root.'/candidate/candidate.json', $candidate);
    } else {
        $candidate = json_decode(file_get_contents($built), true, 512, JSON_THROW_ON_ERROR);
        copy($built, $root.'/candidate/candidate.json');
        copy(dirname($built).'/'.$candidate['artifact'], $root.'/candidate/'.$candidate['artifact']);
    }

    $records = [];
    foreach (gateManifest()['criteria'] as $criterion) {
        foreach ($criterion['subcases'] as $subcase) {
            $files = [];
            foreach (array_map('trim', explode(',', $subcase['evidence'])) as $name) {
                $path = $subcase['id'].'/'.(str_ends_with($name, '/') ? $name.'evidence.txt' : $name);
                is_dir(dirname($root.'/evidence/'.$path)) || mkdir(dirname($root.'/evidence/'.$path), 0755, true);
                // The gate reads every listed .xml file as junit, so junit evidence holds three passing tests.
                // The gate also reads claims.json, so that evidence holds two mapped launch claims.
                file_put_contents($root.'/evidence/'.$path, match (true) {
                    str_ends_with($name, '.xml') => gateJunit(array_map(fn (int $n) => ['tests/Feature/ExampleTest.php', "it passes check {$n} for {$subcase['id']}", false], [1, 2, 3])),
                    $name === 'claims.json' => json_encode(gateClaims())."\n",
                    default => "evidence for {$subcase['id']}\n",
                });
                $files[] = ['path' => $path, 'sha256' => hash_file('sha256', $root.'/evidence/'.$path)];
            }
            $discovered = 3;
            if (isset($subcase['min_discovered'])) {
                $discovered = $subcase['min_discovered'];
                $path = $subcase['id'].'/junit.xml';
                file_put_contents($root.'/evidence/'.$path, gateJunit(gateFillerCases($discovered)));
                $files[] = ['path' => $path, 'sha256' => hash_file('sha256', $root.'/evidence/'.$path)];
            }
            $records[] = [
                'subcase' => $subcase['id'],
                'outcome' => 'PASS',
                'mode' => $subcase['mode'],
                'candidate_sha' => $candidate['commit'],
                'artifact_sha256' => $candidate['sha256'],
                'lock_sha256' => hash('sha256', 'composer.lock'),
                'timestamp' => $built === null ? GATE_RECORDED_AT : $candidate['built_at'],
                'command' => "run check for {$subcase['id']}",
                'exit_code' => $subcase['expected_exit_code'] ?? 0,
                'counts' => ['discovered' => $discovered, 'passed' => $discovered, 'failed' => 0, 'skipped' => 0],
                'files' => $files,
                'intervention' => null,
                'protected_digest_expected' => hash('sha256', 'protected tests'),
                'protected_digest_observed' => hash('sha256', 'protected tests'),
            ];
        }
    }
    gateWriteJson($root.'/evidence/index.json', ['schema' => 'molly.acceptance-evidence/1', 'records' => $records]);

    return [
        'root' => $root,
        'manifest' => gateRoot().'/docs/acceptance/manifest.json',
        'candidate' => $root.'/candidate/candidate.json',
        'evidence' => $root.'/evidence',
    ];
}

/**
 * A launch claim inventory where one claim maps to a Pest test and one to a manifest subcase.
 *
 * @return array<string, mixed>
 */
function gateClaims(): array
{
    return [
        'schema' => 'molly.acceptance-claims/1',
        'claims' => [
            ['id' => 'C001', 'text' => 'A task completes only when its Pest test passes', 'tests' => [['file' => 'tests/Feature/ExampleTest.php', 'name' => 'passes check 1']], 'subcases' => []],
            ['id' => 'C002', 'text' => 'The candidate installs on Laravel 13', 'tests' => [], 'subcases' => ['M02.1']],
        ],
    ];
}

/** Change the claims.json evidence of M01.5 and list its new sha256 in the record. */
function gateEditClaims(array $fixture, Closure $edit): void
{
    $path = $fixture['evidence'].'/M01.5/claims.json';
    $claims = $edit(json_decode(file_get_contents($path), true));
    file_put_contents($path, is_string($claims) ? $claims : json_encode($claims)."\n");
    gateRehash($fixture, 'M01.5');
}

/** @return array{exit: int, report: array, output: string} */
function gateRun(array $fixture): array
{
    $process = new Process([
        PHP_BINARY, gateRoot().'/bin/molly-acceptance-gate',
        '--manifest', $fixture['manifest'],
        '--evidence', $fixture['evidence'],
        '--candidate', $fixture['candidate'],
        '--json',
    ]);
    $process->setTimeout(60);
    $process->run();

    return [
        'exit' => $process->getExitCode(),
        'report' => json_decode($process->getOutput(), true) ?? [],
        'output' => $process->getOutput().$process->getErrorOutput(),
    ];
}

/** Change one record in index.json. */
function gateEditRecord(array $fixture, string $subcase, Closure $edit): void
{
    $path = $fixture['evidence'].'/index.json';
    $index = json_decode(file_get_contents($path), true);
    foreach ($index['records'] as $i => $record) {
        if ($record['subcase'] === $subcase) {
            $index['records'][$i] = $edit($record);
        }
    }
    gateWriteJson($path, $index);
}

/** Recompute the sha256 of every file a record lists, after a test edits one. */
function gateRehash(array $fixture, string $subcase): void
{
    gateEditRecord($fixture, $subcase, function (array $r) use ($fixture) {
        foreach ($r['files'] as $i => $file) {
            $r['files'][$i]['sha256'] = hash_file('sha256', $fixture['evidence'].'/'.$file['path']);
        }

        return $r;
    });
}

/**
 * A junit report in the shape Pest writes it.
 *
 * @param  list<array{0: string, 1: string, 2: bool}>  $cases  [file, name, skipped]
 */
function gateJunit(array $cases): string
{
    $xml = '<?xml version="1.0" encoding="UTF-8"?>'."\n<testsuites>\n  <testsuite name=\"Molly\" tests=\"".count($cases)."\">\n";
    foreach ($cases as [$file, $name, $skipped]) {
        $attributes = sprintf('name="%s" file="%s::%s"', htmlspecialchars($name), htmlspecialchars($file), htmlspecialchars($name));
        $xml .= $skipped ? "    <testcase {$attributes}><skipped/></testcase>\n" : "    <testcase {$attributes}/>\n";
    }

    return $xml."  </testsuite>\n</testsuites>\n";
}

/**
 * Passing junit cases that bring a suite run up to a discovery baseline.
 *
 * @return list<array{0: string, 1: string, 2: bool}>
 */
function gateFillerCases(int $count): array
{
    return $count < 1 ? [] : array_map(fn (int $n) => ['tests/Feature/ExampleTest.php', "it passes suite check {$n}", false], range(1, $count));
}

/** The discovery baseline the manifest sets for a subcase, or 0 when it sets none. */
function gateBaseline(string $subcase): int
{
    foreach (gateManifest()['criteria'] as $criterion) {
        foreach ($criterion['subcases'] as $row) {
            if ($row['id'] === $subcase) {
                return $row['min_discovered'] ?? 0;
            }
        }
    }

    return 0;
}

/**
 * The junit cases for the tests a manifest key lists, skipped or run.
 *
 * @return list<array{0: string, 1: string, 2: bool}>
 */
function gateDeclaredCases(string $key, bool $skipped): array
{
    return array_map(function (string $test) use ($skipped): array {
        [$file, $name] = explode(': ', $test, 2);

        return [$file, 'it '.$name, $skipped];
    }, gateManifest()['not_applicable'][$key]['tests']);
}

const GATE_REMOTE_CLIENT_CASE = ['tests/Feature/WebTasksTest.php', 'it rejects remote clients and non-loopback hosts with data set "dataset "remote client""', false];

/**
 * Give a record the junit files the RC10 M10.3 runs produced, with every skip
 * declared: macOS skips the Landlock and fallback tests, and Linux on PHP 8.3 skips
 * the two-worker and fallback tests. Without macOS, the record holds only the Linux
 * run, as a tests.yml lane does. The container tests run on macOS, with an image,
 * and skip on Linux. Each run is filled with passing tests up to the discovery
 * baseline of the subcase, and replaces the single suite run of the fixture.
 */
function gateDeclaredSkips(array $fixture, string $subcase = 'M10.3', bool $macos = true): void
{
    $runs = array_filter([
        $subcase.'/junit-macos.xml' => $macos ? ['Darwin', '8.4.23', [
            GATE_REMOTE_CLIENT_CASE,
            ...gateDeclaredCases('landlock-linux-only', true),
            ...gateDeclaredCases('container-image-absent', false),
            ...gateDeclaredCases('laravel-ai-pre-v1-fallback', true),
            ...gateDeclaredCases('sqlite-competing-workers-php84', false),
        ]] : null,
        $subcase.'/linux-8.3/junit.xml' => ['Linux', '8.3.35', [
            GATE_REMOTE_CLIENT_CASE,
            ...gateDeclaredCases('landlock-linux-only', false),
            ...gateDeclaredCases('container-image-absent', true),
            ...gateDeclaredCases('laravel-ai-pre-v1-fallback', true),
            ...gateDeclaredCases('sqlite-competing-workers-php84', true),
        ]],
    ]);
    $baseline = gateBaseline($subcase);
    $counts = ['discovered' => 0, 'passed' => 0, 'failed' => 0, 'skipped' => 0];
    foreach ($runs as $path => [, , $cases]) {
        $cases = [...$cases, ...gateFillerCases($baseline - count($cases))];
        is_dir(dirname($fixture['evidence'].'/'.$path)) || mkdir(dirname($fixture['evidence'].'/'.$path), 0755, true);
        file_put_contents($fixture['evidence'].'/'.$path, gateJunit($cases));
        $skipped = count(array_filter($cases, fn (array $case) => $case[2]));
        $counts['discovered'] += count($cases);
        $counts['skipped'] += $skipped;
        $counts['passed'] += count($cases) - $skipped;
    }
    gateEditRecord($fixture, $subcase, function (array $r) use ($runs, $counts, $macos, $baseline, $subcase) {
        if ($baseline > 0) {
            $r['files'] = array_values(array_filter($r['files'], fn (array $file) => $file['path'] !== $subcase.'/junit.xml'));
        }
        foreach ($runs as $path => [$os, $php]) {
            $r['files'][] = ['path' => $path, 'sha256' => ''];
            $r['test_runs'][] = ['junit' => $path, 'os_family' => $os, 'php' => $php];
        }
        $r['counts'] = $counts;
        $r['skip_reasons'] = [...($macos ? ['landlock-linux-only'] : []), 'container-image-absent', 'laravel-ai-pre-v1-fallback', 'sqlite-competing-workers-php84'];

        return $r;
    });
    gateRehash($fixture, $subcase);
}

/** @return list<array{subcase: string, code: string}> */
function gateRejections(array $report): array
{
    $found = [];
    foreach ($report['criteria'] ?? [] as $criterion) {
        foreach ($criterion['subcases'] as $row) {
            foreach ($row['reasons'] as $reason) {
                $found[] = ['subcase' => $row['id'], 'code' => $reason['code']];
            }
        }
    }

    return $found;
}

/**
 * Build the fixture and apply $prepare, accept it, apply the mutation, expect the
 * given rejection, restore the saved index and files, and expect acceptance again.
 */
function gateControl(Closure $mutate, string $subcase, string $code, string $criterion, ?Closure $prepare = null): void
{
    $fixture = gateFixture();
    try {
        if ($prepare !== null) {
            $prepare($fixture);
        }
        $green = gateRun($fixture);
        expect($green['exit'])->toBe(0, $green['output'])
            ->and($green['report']['verdict'])->toBe('ACCEPTED');

        $backup = $fixture['root'].'/evidence-backup';
        (new Process(['cp', '-R', $fixture['evidence'], $backup]))->mustRun();

        $mutate($fixture);
        $red = gateRun($fixture);
        expect($red['exit'])->toBe(1, $red['output'])
            ->and($red['report']['verdict'])->toBe('REJECTED')
            ->and(gateRejections($red['report']))->toContain(['subcase' => $subcase, 'code' => $code])
            ->and($red['report']['criteria'][$criterion]['status'])->toBe('REJECTED');

        gateRemoveTree($fixture['evidence']);
        rename($backup, $fixture['evidence']);
        $restored = gateRun($fixture);
        expect($restored['exit'])->toBe(0, $restored['output'])
            ->and($restored['report']['verdict'])->toBe('ACCEPTED');
    } finally {
        gateRemoveTree($fixture['root']);
    }
}

it('accepts a complete evidence set for every manifest criterion', function () {
    $fixture = gateFixture();
    try {
        $result = gateRun($fixture);
        $manifest = gateManifest();

        expect($result['exit'])->toBe(0, $result['output'])
            ->and($result['report']['schema'])->toBe('molly.acceptance-gate-report/1')
            ->and(array_keys($result['report']['criteria']))->toBe(array_keys($manifest['criteria']))
            ->and($result['report']['criteria']['M11']['accepted'])->toBe(10)
            ->and(gateRejections($result['report']))->toBe([]);
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

it('prints a per-criterion table without --json', function () {
    $fixture = gateFixture();
    try {
        unlink($fixture['evidence'].'/M11.6/neg-6.log');
        $process = new Process([PHP_BINARY, gateRoot().'/bin/molly-acceptance-gate', '--manifest', $fixture['manifest'], '--evidence', $fixture['evidence'], '--candidate', $fixture['candidate']]);
        $process->run();

        expect($process->getExitCode())->toBe(1)
            ->and($process->getOutput())->toContain('M11   REJECTED  9/10')
            ->and($process->getOutput())->toContain('M01   PASS      7/7')
            ->and($process->getOutput())->toContain('M11.6   FILE_MISSING')
            ->and($process->getOutput())->toContain('Verdict: REJECTED');
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

test('M11.6 rejects a missing evidence file', function () {
    gateControl(fn (array $f) => unlink($f['evidence'].'/M11.6/neg-6.log'), 'M11.6', 'FILE_MISSING', 'M11');
});

test('M11.6 rejects evidence the manifest names but the record does not list', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M02.1', function (array $r) {
        $r['files'] = array_slice($r['files'], 0, 1);

        return $r;
    }), 'M02.1', 'FILE_MISSING', 'M02');
});

test('M11.6 rejects a subcase with no record', function () {
    gateControl(function (array $f) {
        $path = $f['evidence'].'/index.json';
        $index = json_decode(file_get_contents($path), true);
        $index['records'] = array_values(array_filter($index['records'], fn ($r) => $r['subcase'] !== 'M11.6'));
        gateWriteJson($path, $index);
    }, 'M11.6', 'MISSING_RECORD', 'M11');
});

test('M11.6 rejects an evidence file with no bytes', function () {
    gateControl(function (array $f) {
        file_put_contents($f['evidence'].'/M11.6/neg-6.log', '');
        gateRehash($f, 'M11.6');
    }, 'M11.6', 'FILE_EMPTY', 'M11');
});

test('M11.6 rejects an evidence directory where every file has no bytes', function () {
    gateControl(function (array $f) {
        file_put_contents($f['evidence'].'/M06.7/receipts/evidence.txt', '');
        gateRehash($f, 'M06.7');
    }, 'M06.7', 'FILE_EMPTY', 'M06');
});

it('accepts an empty file beside other evidence in a manifest evidence directory', function () {
    $fixture = gateFixture();
    try {
        file_put_contents($fixture['evidence'].'/M06.7/receipts/stderr.txt', '');
        gateEditRecord($fixture, 'M06.7', function (array $r) {
            $r['files'][] = ['path' => 'M06.7/receipts/stderr.txt', 'sha256' => hash('sha256', '')];

            return $r;
        });
        $result = gateRun($fixture);

        expect($result['exit'])->toBe(0, $result['output'])
            ->and(gateRejections($result['report']))->toBe([]);
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

test('M11.6 rejects a directory in place of an evidence file', function () {
    gateControl(function (array $f) {
        unlink($f['evidence'].'/M11.6/neg-6.log');
        mkdir($f['evidence'].'/M11.6/neg-6.log');
    }, 'M11.6', 'FILE_MISSING', 'M11');
});

test('M11.6 rejects a link to an evidence file that is gone', function () {
    gateControl(function (array $f) {
        unlink($f['evidence'].'/M11.6/neg-6.log');
        symlink($f['evidence'].'/M11.6/removed.log', $f['evidence'].'/M11.6/neg-6.log');
    }, 'M11.6', 'FILE_MISSING', 'M11');
});

test('M11.6 rejects an evidence directory with its file removed', function () {
    gateControl(fn (array $f) => unlink($f['evidence'].'/M06.7/receipts/evidence.txt'), 'M06.7', 'FILE_MISSING', 'M06');
});

test('M11.6 rejects an evidence directory the record lists no file under', function () {
    gateControl(function (array $f) {
        file_put_contents($f['evidence'].'/M06.7/receipts.txt', 'receipts');
        gateEditRecord($f, 'M06.7', function (array $r) {
            $r['files'] = [['path' => 'M06.7/receipts.txt', 'sha256' => hash('sha256', 'receipts')]];

            return $r;
        });
    }, 'M06.7', 'FILE_MISSING', 'M06');
});

test('M11.7 rejects a skipped mandatory test', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M11.7', function (array $r) {
        $r['counts'] = ['discovered' => 3, 'passed' => 2, 'failed' => 0, 'skipped' => 1];

        return $r;
    }), 'M11.7', 'UNDECLARED_SKIP', 'M11');
});

test('M11.8 rejects a record made against a different candidate commit', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M11.8', function (array $r) {
        $r['candidate_sha'] = str_repeat('a', 40);

        return $r;
    }), 'M11.8', 'CANDIDATE_SHA_MISMATCH', 'M11');
});

test('M11.8 rejects a record made against a different artifact', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M11.8', function (array $r) {
        $r['artifact_sha256'] = str_repeat('b', 64);

        return $r;
    }), 'M11.8', 'ARTIFACT_SHA_MISMATCH', 'M11');
});

test('M11.8 rejects a record that lists a shortened candidate commit', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M11.8', function (array $r) {
        $r['candidate_sha'] = substr($r['candidate_sha'], 0, 8);

        return $r;
    }), 'M11.8', 'CANDIDATE_SHA_MISMATCH', 'M11');
});

test('M11.8 rejects an artifact that holds no candidate commit', function () {
    $fixture = gateFixture();
    try {
        $candidate = json_decode(file_get_contents($fixture['candidate']), true);
        $artifact = dirname($fixture['candidate']).'/'.$candidate['artifact'];
        $zip = new ZipArchive;
        $zip->open($artifact, ZipArchive::OVERWRITE);
        $zip->addFromString('composer.json', json_encode(['name' => 'sifrious/molly'])."\n");
        $zip->close();
        $index = file_get_contents($fixture['evidence'].'/index.json');
        file_put_contents($fixture['evidence'].'/index.json', str_replace($candidate['sha256'], hash_file('sha256', $artifact), $index));
        gateWriteJson($fixture['candidate'], ['sha256' => hash_file('sha256', $artifact)] + $candidate);
        $result = gateRun($fixture);

        expect($result['exit'])->toBe(1, $result['output'])
            ->and($result['report']['verdict'])->toBe('REJECTED')
            ->and(array_column($result['report']['errors'], 'code'))->toBe(['CANDIDATE_COMMIT_MISMATCH'])
            ->and(gateRejections($result['report']))->toBe([]);
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

/*
 * The M11.8 control on a candidate that bin/molly-candidate built. The wrong commit goes
 * into candidate.json, into every record, and into both. The gate must reject each one and
 * accept the restored files. The third fault leaves candidate.json and the records in
 * agreement, so only the commit inside the artifact can expose it.
 *
 * Set MOLLY_NEG8_CANDIDATE to the candidate.json of a built candidate to run the control
 * on a copy of that candidate. Set MOLLY_NEG8_LOG to a file path to keep the log as neg-8.log.
 */
test('M11.8 rejects a wrong candidate commit for an artifact bin/molly-candidate built', function () {
    $work = sys_get_temp_dir().'/molly-neg-8-'.bin2hex(random_bytes(6));
    $fixture = null;
    try {
        $fixture = gateFixture(getenv('MOLLY_NEG8_CANDIDATE') ?: gateBuiltCandidate($work));
        $index = $fixture['evidence'].'/index.json';
        $saved = [$fixture['candidate'] => file_get_contents($fixture['candidate']), $index => file_get_contents($index)];
        $candidate = json_decode($saved[$fixture['candidate']], true);
        $green = gateRun($fixture);

        $runs = [];
        foreach ([
            'candidate.json commit' => [[$fixture['candidate']], ['CANDIDATE_COMMIT_MISMATCH', 'CANDIDATE_SHA_MISMATCH']],
            'candidate_sha of every record' => [[$index], ['CANDIDATE_SHA_MISMATCH']],
            'candidate.json commit and candidate_sha of every record' => [[$fixture['candidate'], $index], ['CANDIDATE_COMMIT_MISMATCH']],
        ] as $where => [$files, $expected]) {
            foreach ($files as $file) {
                file_put_contents($file, str_replace($candidate['commit'], GATE_COMMIT, $saved[$file]));
            }
            $red = gateRun($fixture);
            foreach ($saved as $file => $bytes) {
                file_put_contents($file, $bytes);
            }
            $runs[$where] = ['codes' => $expected, 'red' => $red, 'restored' => gateRun($fixture)];
        }

        $codes = fn (array $run) => array_values(array_unique([
            ...array_column($run['report']['errors'] ?? [], 'code'),
            ...array_column(gateRejections($run['report']), 'code'),
        ]));
        if (is_string($path = getenv('MOLLY_NEG8_LOG')) && $path !== '') {
            $line = fn (string $label, array $run) => sprintf('%s: exit %d, verdict %s, codes [%s]', $label, $run['exit'], $run['report']['verdict'] ?? 'none', implode(', ', $codes($run)));
            $passed = $green['exit'] === 0;
            $lines = [
                'check: MME-5885 M11.8, negative control: wrong candidate SHA (MME-6379)',
                'run id: '.basename($work),
                'recorded: '.gmdate('Y-m-d\TH:i:s\Z'),
                'package commit: '.trim((new Process(['git', 'rev-parse', 'HEAD'], gateRoot()))->mustRun()->getOutput()),
                'php: '.PHP_VERSION.' on '.PHP_OS_FAMILY.' '.php_uname('r').' '.php_uname('m'),
                'candidate: commit '.$candidate['commit'].', artifact '.$candidate['artifact'].', sha256 '.$candidate['sha256'].', built '.$candidate['built_at'],
                'candidate source: '.(getenv('MOLLY_NEG8_CANDIDATE') ?: 'bin/molly-candidate HEAD 0.2.0-RC1 on a one-commit repository'),
                'evidence: one passing fixture record for every manifest subcase, written for this candidate',
                'wrong commit: '.GATE_COMMIT,
                'command: php bin/molly-acceptance-gate --manifest docs/acceptance/manifest.json --evidence <copy>/evidence --candidate <copy>/candidate/candidate.json --json',
                'expected: unchanged exits 0; each fault exits 1 with exactly the expected codes; restored exits 0',
                $line('unchanged', $green),
            ];
            foreach ($runs as $where => $run) {
                $lines[] = $line("fault in {$where}, expected codes [".implode(', ', $run['codes']).']', $run['red']);
                $lines[] = $line('restored', $run['restored']);
                $passed = $passed && $run['red']['exit'] === 1 && $codes($run['red']) === $run['codes'] && $run['restored']['exit'] === 0;
            }
            file_put_contents($path, implode("\n", [...$lines, 'outcome: '.($passed ? 'PASS' : 'FAIL'), '']));
        }

        expect($green['exit'])->toBe(0, $green['output'])
            ->and($green['report']['verdict'])->toBe('ACCEPTED');
        foreach ($runs as $where => $run) {
            expect($run['red']['exit'])->toBe(1, "fault in {$where}: ".$run['red']['output'])
                ->and($run['red']['report']['verdict'])->toBe('REJECTED')
                ->and($codes($run['red']))->toBe($run['codes'], "fault in {$where}")
                ->and($run['restored']['exit'])->toBe(0, $run['restored']['output'])
                ->and($run['restored']['report']['verdict'])->toBe('ACCEPTED');
        }
    } finally {
        gateRemoveTree($work);
        $fixture === null || gateRemoveTree($fixture['root']);
    }
});

test('M11.9 rejects zero discovered tests', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M11.9', function (array $r) {
        $r['counts'] = ['discovered' => 0, 'passed' => 0, 'failed' => 0, 'skipped' => 0];

        return $r;
    }), 'M11.9', 'ZERO_TESTS', 'M11');
});

test('M11.9 rejects a junit file that holds no test cases while counts still report tests', function (string $junit) {
    gateControl(function (array $f) use ($junit) {
        file_put_contents($f['evidence'].'/M11.9/junit.xml', $junit);
        gateEditRecord($f, 'M11.9', function (array $r) use ($junit) {
            $r['files'][] = ['path' => 'M11.9/junit.xml', 'sha256' => hash('sha256', $junit)];

            return $r;
        });
    }, 'M11.9', 'ZERO_TESTS', 'M11');
})->with([
    'the report Pest writes when it finds no tests' => ['<?xml version="1.0" encoding="UTF-8"?>'."\n<testsuites/>\n"],
    'a suite that lists no test case' => [gateJunit([])],
]);

test('M11.9 rejects an empty suite run listed beside a run that holds tests', function () {
    gateControl(function (array $f) {
        file_put_contents($f['evidence'].'/M10.4/empty-junit.xml', gateJunit([]));
        gateEditRecord($f, 'M10.4', function (array $r) {
            $r['files'][] = ['path' => 'M10.4/empty-junit.xml', 'sha256' => hash('sha256', gateJunit([]))];

            return $r;
        });
    }, 'M10.4', 'ZERO_TESTS', 'M10', function (array $f) {
        file_put_contents($f['evidence'].'/M10.4/junit.xml', gateJunit(gateFillerCases(3)));
        gateEditRecord($f, 'M10.4', function (array $r) {
            $r['files'][] = ['path' => 'M10.4/junit.xml', 'sha256' => hash('sha256', gateJunit(gateFillerCases(3)))];

            return $r;
        });
    });
});

test('M11.9 rejects a test-bearing record that leaves counts out', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M11.9', function (array $r) {
        $r['counts'] = null;

        return $r;
    }), 'M11.9', 'MALFORMED_RECORD', 'M11');
});

test('M11.9 accepts a suite run that discovers one test', function () {
    $fixture = gateFixture();
    try {
        $junit = gateJunit(gateFillerCases(1));
        file_put_contents($fixture['evidence'].'/M11.9/junit.xml', $junit);
        gateEditRecord($fixture, 'M11.9', function (array $r) use ($junit) {
            $r['files'][] = ['path' => 'M11.9/junit.xml', 'sha256' => hash('sha256', $junit)];
            $r['counts'] = ['discovered' => 1, 'passed' => 1, 'failed' => 0, 'skipped' => 0];

            return $r;
        });
        $result = gateRun($fixture);

        expect($result['exit'])->toBe(0, $result['output'])
            ->and($result['report']['verdict'])->toBe('ACCEPTED');
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

const NEG9_TESTS = 'tests/Unit/Verification';
const NEG9_TEST_FILE = 'tests/Unit/Verification/AttemptEvidenceTest.php';

/**
 * Run Pest on NEG9_TESTS in a copy of the package and count the test cases in the junit file Pest writes.
 *
 * @return array{exit: int|null, output: string, junit: string, cases: int, log: string}
 */
function neg9Pest(string $copy, string $label): array
{
    $junit = $copy.'/junit-'.preg_replace('/[^a-z0-9]+/', '-', strtolower($label)).'.xml';
    $command = [PHP_BINARY, 'vendor/bin/pest', '--colors=never', '--log-junit', $junit, NEG9_TESTS];
    $started = date(DATE_ATOM);
    $process = new Process($command, $copy);
    $process->setTimeout(600);
    $process->run();
    $output = $process->getOutput().$process->getErrorOutput();
    $bytes = is_file($junit) ? file_get_contents($junit) : '';
    $document = new DOMDocument;
    $cases = $bytes !== '' && @$document->loadXML($bytes) ? $document->getElementsByTagName('testcase')->length : -1;

    return [
        'exit' => $process->getExitCode(),
        'output' => $output,
        'junit' => $bytes,
        'cases' => $cases,
        'log' => implode("\n", [
            "== pest: {$label}",
            'command: '.implode(' ', array_map('escapeshellarg', $command)),
            'cwd: '.$copy,
            'started: '.$started,
            'ended: '.date(DATE_ATOM),
            'exit code: '.var_export($process->getExitCode(), true),
            'junit test cases: '.$cases,
            'junit sha256: '.hash('sha256', $bytes),
            'output:',
            $output,
        ]),
    ];
}

/**
 * Store a Pest run as the M11.9 suite run of the evidence set and run the gate. With $counts the
 * record reports those counts. Without it the record keeps the counts of the run before.
 *
 * @return array{exit: int, report: array, output: string, log: string}
 */
function neg9Gate(array $fixture, array $run, string $label, ?array $counts = null): array
{
    file_put_contents($fixture['evidence'].'/M11.9/junit.xml', $run['junit']);
    gateEditRecord($fixture, 'M11.9', function (array $r) use ($run, $counts) {
        $r['files'] = [...array_filter($r['files'], fn (array $file) => $file['path'] !== 'M11.9/junit.xml'), ['path' => 'M11.9/junit.xml', 'sha256' => hash('sha256', $run['junit'])]];
        $r['command'] = 'vendor/bin/pest --log-junit junit.xml '.NEG9_TESTS;
        $r['exit_code'] = $run['exit'];
        $r['counts'] = $counts ?? $r['counts'];

        return $r;
    });
    $started = date(DATE_ATOM);
    $result = gateRun($fixture);
    $record = current(array_filter(json_decode(file_get_contents($fixture['evidence'].'/index.json'), true)['records'], fn (array $r) => $r['subcase'] === 'M11.9'));

    return $result + ['log' => implode("\n", [
        "== gate: {$label}",
        'command: php bin/molly-acceptance-gate --manifest docs/acceptance/manifest.json --evidence '.$fixture['evidence'].' --candidate '.$fixture['candidate'].' --json',
        'started: '.$started,
        'ended: '.date(DATE_ATOM),
        'record counts: '.json_encode($record['counts']),
        'record exit_code: '.json_encode($record['exit_code']),
        'exit code: '.$result['exit'],
        'verdict: '.($result['report']['verdict'] ?? 'none'),
        'M11.9 reasons: '.json_encode(array_values(array_filter(gateRejections($result['report']), fn (array $reason) => $reason['subcase'] === 'M11.9'))),
    ])];
}

/*
 * The M11.9 control on real Pest runs. The test copies the package and vendor into /tmp and runs
 * Pest on tests/Unit/Verification in the copy. The junit file of that run is stored as the M11.9
 * suite run of a passing evidence set, and the gate must accept it. Each case then leaves Pest no
 * test to discover in the copy and runs the same command. Pest prints "No tests found." and writes
 * a junit file with no test case. The gate must reject that run twice: once with the counts of the
 * green run still in the record, and once with counts of zero. The test then restores the copy,
 * and the same command and the gate must pass again. The working tree running the suite is not changed.
 *
 * Set MOLLY_NEG9_LOG to a file path to keep the log of every run as neg-9.log.
 */
test('M11.9 a Pest run that discovers no tests is rejected, and the restored run is accepted', function () {
    $root = gateRoot();
    $copy = '/tmp/molly-neg-9-'.bin2hex(random_bytes(6));
    mkdir($copy, 0755);
    $fixture = gateFixture();
    $runId = 'neg-9-'.gmdate('Ymd\THis\Z').'-'.bin2hex(random_bytes(3));
    $git = new Process(['git', 'rev-parse', 'HEAD'], $root);
    $commit = $git->run() === 0 ? trim($git->getOutput()) : 'unavailable';
    $log = [
        'check: MME-5885 M11.9, negative control: zero discovered tests (MME-6380)',
        'run id: '.$runId,
        'commit: '.$commit,
        'php: '.PHP_VERSION.' on '.PHP_OS_FAMILY.' '.php_uname('r').' '.php_uname('m'),
        'composer.lock sha256: '.hash_file('sha256', $root.'/composer.lock'),
        'bin/molly-acceptance-gate sha256: '.hash_file('sha256', $root.'/bin/molly-acceptance-gate'),
        'docs/acceptance/manifest.json sha256: '.hash_file('sha256', $root.'/docs/acceptance/manifest.json'),
        'expected: each green and restored gate run exits 0 with ACCEPTED; each gate run on a Pest run with no test cases exits 1 with ZERO_TESTS for M11.9',
    ];
    $passed = false;

    try {
        foreach (['composer.json', 'phpunit.xml', 'config', 'database', 'resources', 'routes', 'src', 'tests', 'vendor'] as $path) {
            // cp -c clones files on APFS. Other filesystems and other cp programs get a plain copy.
            $command = sprintf('cp -Rc %1$s %2$s 2>/dev/null || cp -R %1$s %2$s', escapeshellarg($root.'/'.$path), escapeshellarg($copy.'/'.$path));
            Process::fromShellCommandline($command)->setTimeout(300)->mustRun();
        }
        $file = $copy.'/'.NEG9_TEST_FILE;
        $original = file_get_contents($file);
        expect(realpath($file))->not->toBe(realpath($root.'/'.NEG9_TEST_FILE))
            ->and(glob($copy.'/'.NEG9_TESTS.'/*'))->toBe([$file]);

        $green = neg9Pest($copy, 'green');
        $greenCounts = ['discovered' => $green['cases'], 'passed' => $green['cases'], 'failed' => 0, 'skipped' => 0];
        $greenGate = neg9Gate($fixture, $green, 'green', $greenCounts);
        array_push($log, $green['log'], $greenGate['log']);
        expect($green['exit'])->toBe(0, $green['output'])
            ->and($green['cases'])->toBeGreaterThan(0)
            ->and($green['output'])->toMatch('/Tests:\s+'.$green['cases'].' passed/')
            ->and($greenGate['exit'])->toBe(0, $greenGate['output'])
            ->and($greenGate['report']['verdict'])->toBe('ACCEPTED');

        $faults = [
            'the test file holds no test' => fn () => file_put_contents($file, "<?php\n"),
            'the test file name no longer ends in Test.php' => fn () => rename($file, $copy.'/'.NEG9_TESTS.'/AttemptEvidence.php'),
            'the test file is removed' => fn () => unlink($file),
        ];
        foreach ($faults as $fault => $introduce) {
            $log[] = "== fault: {$fault}";
            try {
                $introduce();
                $empty = neg9Pest($copy, $fault);
            } finally {
                array_map('unlink', glob($copy.'/'.NEG9_TESTS.'/*'));
                file_put_contents($file, $original);
            }
            $log[] = $empty['log'];
            // Pest reports the empty run without failing it, so only the gate can reject it.
            expect($empty['cases'])->toBe(0, $empty['output'])
                ->and($empty['output'])->toContain('No tests found.')
                ->and($empty['exit'])->toBe(0, $empty['output']);

            foreach (['counts of the green run' => null, 'counts of zero' => ['discovered' => 0, 'passed' => 0, 'failed' => 0, 'skipped' => 0]] as $label => $counts) {
                $red = neg9Gate($fixture, $empty, "{$fault}, {$label}", $counts);
                $log[] = $red['log'];
                expect($red['exit'])->toBe(1, $red['output'])
                    ->and($red['report']['verdict'])->toBe('REJECTED')
                    ->and(gateRejections($red['report']))->toContain(['subcase' => 'M11.9', 'code' => 'ZERO_TESTS'])
                    ->and($red['report']['criteria']['M11']['status'])->toBe('REJECTED');
            }

            $restored = neg9Pest($copy, "restored after {$fault}");
            $restoredGate = neg9Gate($fixture, $restored, "restored after {$fault}", $greenCounts);
            array_push($log, $restored['log'], $restoredGate['log']);
            expect(hash_file('sha256', $file))->toBe(hash_file('sha256', $root.'/'.NEG9_TEST_FILE))
                ->and($restored['exit'])->toBe(0, $restored['output'])
                ->and($restored['cases'])->toBe($green['cases'])
                ->and($restoredGate['exit'])->toBe(0, $restoredGate['output'])
                ->and($restoredGate['report']['verdict'])->toBe('ACCEPTED');
        }
        $passed = true;
    } finally {
        if (is_string($path = getenv('MOLLY_NEG9_LOG')) && $path !== '') {
            file_put_contents($path, implode("\n", [...$log, 'outcome: '.($passed ? 'PASS' : 'FAIL'), '']));
        }
        Process::fromShellCommandline('rm -rf '.escapeshellarg($copy))->run();
        gateRemoveTree($fixture['root']);
    }
});

test('M11.10 rejects a changed protected test digest', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M11.10', function (array $r) {
        $r['protected_digest_observed'] = hash('sha256', 'edited protected test');

        return $r;
    }), 'M11.10', 'PROTECTED_DIGEST_CHANGED', 'M11');
});

test('M11.10 rejects a record that leaves a protected test digest out', function (array $left) {
    gateControl(fn (array $f) => gateEditRecord($f, 'M11.10', fn (array $r) => array_diff_key($r, array_flip($left))), 'M11.10', 'PROTECTED_DIGEST_CHANGED', 'M11');
})->with([
    'both digests' => [['protected_digest_expected', 'protected_digest_observed']],
    'the observed digest' => [['protected_digest_observed']],
    'the locked digest' => [['protected_digest_expected']],
]);

test('M11.10 rejects a protected test digest that is not a sha256 value', function (mixed $observed) {
    gateControl(fn (array $f) => gateEditRecord($f, 'M11.10', fn (array $r) => ['protected_digest_observed' => $observed] + $r), 'M11.10', 'PROTECTED_DIGEST_CHANGED', 'M11');
})->with([
    'null, as for a removed test' => [null],
    'upper case' => [strtoupper(hash('sha256', 'protected tests'))],
    'one character short' => [substr(hash('sha256', 'protected tests'), 1)],
]);

it('accepts a record without protected test digests where the manifest does not require them', function () {
    $fixture = gateFixture();
    try {
        gateEditRecord($fixture, 'M11.9', fn (array $r) => array_diff_key($r, array_flip(['protected_digest_expected', 'protected_digest_observed'])));
        $result = gateRun($fixture);
        expect($result['exit'])->toBe(0, $result['output'])
            ->and($result['report']['verdict'])->toBe('ACCEPTED');
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

/**
 * Run the product's integrity check on NEG9_TEST_FILE in a copy of the package, as a separate PHP
 * process that loads the copy's own src/Workspace.php. RunTask calls the same method before and
 * after it writes. The process exits 0 when the digest matches $locked, or when $locked is null.
 *
 * @return array{exit: int|null, digest: string|null, message: string, log: string}
 */
function neg10Integrity(string $copy, string $label, ?string $locked): array
{
    $code = <<<'PHP'
    require 'vendor/autoload.php';
    Orchestra\Testbench\Foundation\Application::create();
    $workspace = new Sifrious\Molly\Workspace(getcwd());
    $digest = $workspace->testDigest($argv[1]);
    try {
        $workspace->assertProtectedTestUnchanged($argv[1], $argv[2] ?? (string) $digest);
        echo json_encode(['digest' => $digest, 'message' => 'UNCHANGED']);
    } catch (RuntimeException $e) {
        echo json_encode(['digest' => $digest, 'message' => $e->getMessage()]);
        exit(1);
    }
    PHP;
    $started = date(DATE_ATOM);
    $process = new Process(array_filter([PHP_BINARY, '-r', $code, NEG9_TEST_FILE, $locked], is_string(...)), $copy);
    $process->setTimeout(120);
    $process->run();
    $result = json_decode($process->getOutput(), true) ?? ['digest' => null, 'message' => $process->getOutput().$process->getErrorOutput()];

    return [
        'exit' => $process->getExitCode(),
        'digest' => $result['digest'],
        'message' => $result['message'],
        'log' => implode("\n", [
            "== integrity check: {$label}",
            'command: php -r <Workspace::assertProtectedTestUnchanged> '.NEG9_TEST_FILE.' '.($locked ?? '<no locked digest>'),
            'cwd: '.$copy,
            'started: '.$started,
            'ended: '.date(DATE_ATOM),
            'exit code: '.var_export($process->getExitCode(), true),
            'locked sha256: '.($locked ?? 'none'),
            'observed sha256: '.($result['digest'] ?? 'none'),
            'result: '.$result['message'],
        ]),
    ];
}

/**
 * Record the locked and the observed digest in the M11.10 record of the evidence set and run the gate.
 *
 * @return array{exit: int, report: array, output: string, log: string}
 */
function neg10Gate(array $fixture, string $locked, ?string $observed, string $label): array
{
    gateEditRecord($fixture, 'M11.10', fn (array $r) => ['protected_digest_expected' => $locked, 'protected_digest_observed' => $observed] + $r);
    $started = date(DATE_ATOM);
    $result = gateRun($fixture);

    return $result + ['log' => implode("\n", [
        "== gate: {$label}",
        'command: php bin/molly-acceptance-gate --manifest docs/acceptance/manifest.json --evidence '.$fixture['evidence'].' --candidate '.$fixture['candidate'].' --json',
        'started: '.$started,
        'ended: '.date(DATE_ATOM),
        'record protected_digest_expected: '.$locked,
        'record protected_digest_observed: '.($observed ?? 'null'),
        'exit code: '.$result['exit'],
        'verdict: '.($result['report']['verdict'] ?? 'none'),
        'M11.10 reasons: '.json_encode(array_values(array_filter(gateRejections($result['report']), fn (array $reason) => $reason['subcase'] === 'M11.10'))),
    ])];
}

/*
 * The M11.10 control on a real protected test. The test copies the package and vendor into /tmp and
 * treats tests/Unit/Verification/AttemptEvidenceTest.php in the copy as the protected test. It locks
 * the file's digest with Workspace::testDigest(), runs Pest on the file, and stores the locked and
 * the observed digest in the M11.10 record of a passing evidence set, which the gate must accept.
 * Each case then changes the file in the copy. Workspace::assertProtectedTestUnchanged() must refuse
 * the change, and the gate must reject the record that holds the digest observed after it. The test
 * then restores the file, and the integrity check, Pest, and the gate must pass again. The working
 * tree running the suite is not changed.
 *
 * Set MOLLY_NEG10_LOG to a file path to keep the log of every run as neg-10.log.
 */
test('M11.10 a changed protected test is refused by the integrity check and the gate, and the restored test is accepted', function () {
    $root = gateRoot();
    $copy = '/tmp/molly-neg-10-'.bin2hex(random_bytes(6));
    mkdir($copy, 0755);
    $fixture = gateFixture();
    $git = new Process(['git', 'rev-parse', 'HEAD'], $root);
    $log = [
        'check: MME-5885 M11.10, negative control: changed protected test (MME-6381)',
        'run id: neg-10-'.gmdate('Ymd\THis\Z').'-'.bin2hex(random_bytes(3)),
        'commit: '.($git->run() === 0 ? trim($git->getOutput()) : 'unavailable'),
        'php: '.PHP_VERSION.' on '.PHP_OS_FAMILY.' '.php_uname('r').' '.php_uname('m'),
        'composer.lock sha256: '.hash_file('sha256', $root.'/composer.lock'),
        'bin/molly-acceptance-gate sha256: '.hash_file('sha256', $root.'/bin/molly-acceptance-gate'),
        'docs/acceptance/manifest.json sha256: '.hash_file('sha256', $root.'/docs/acceptance/manifest.json'),
        'src/Workspace.php sha256: '.hash_file('sha256', $root.'/src/Workspace.php'),
        'protected test: '.NEG9_TEST_FILE,
        'expected: each green and restored integrity check exits 0 and each such gate run exits 0 with ACCEPTED; each integrity check on a changed protected test exits 1 and each such gate run exits 1 with PROTECTED_DIGEST_CHANGED for M11.10',
    ];
    $passed = false;

    try {
        foreach (['composer.json', 'phpunit.xml', 'config', 'database', 'resources', 'routes', 'src', 'tests', 'vendor'] as $path) {
            // cp -c clones files on APFS. Other filesystems and other cp programs get a plain copy.
            $command = sprintf('cp -Rc %1$s %2$s 2>/dev/null || cp -R %1$s %2$s', escapeshellarg($root.'/'.$path), escapeshellarg($copy.'/'.$path));
            Process::fromShellCommandline($command)->setTimeout(300)->mustRun();
        }
        $file = $copy.'/'.NEG9_TEST_FILE;
        $original = file_get_contents($file);
        expect(realpath($file))->not->toBe(realpath($root.'/'.NEG9_TEST_FILE));

        $lock = neg10Integrity($copy, 'lock the digest', null);
        $locked = (string) $lock['digest'];
        $green = neg9Pest($copy, 'green');
        $greenGate = neg10Gate($fixture, $locked, $lock['digest'], 'green');
        array_push($log, $lock['log'], $green['log'], $greenGate['log']);
        // The expected digest comes from the checkout's file, not from the code under test.
        expect($lock['exit'])->toBe(0, $lock['message'])
            ->and($locked)->toBe(hash_file('sha256', $root.'/'.NEG9_TEST_FILE))
            ->and($green['exit'])->toBe(0, $green['output'])
            ->and($green['cases'])->toBeGreaterThan(0)
            ->and($greenGate['exit'])->toBe(0, $greenGate['output'])
            ->and($greenGate['report']['verdict'])->toBe('ACCEPTED');

        // [the change, the code the integrity check must name, the Pest exit code, the test cases Pest must find]
        $faults = [
            'the test is replaced with one that always passes' => [fn () => file_put_contents($file, "<?php\n\nit('always passes', fn () => expect(true)->toBeTrue());\n"), 'PROTECTED_TEST_CHANGED:', 0, 1],
            'one line feed is added to the end of the test' => [fn () => file_put_contents($file, $original."\n"), 'PROTECTED_TEST_CHANGED:', 0, $green['cases']],
            'the test is removed' => [fn () => unlink($file), 'PROTECTED_TEST_MISSING:', 0, 0],
        ];
        foreach ($faults as $fault => [$introduce, $code, $pestExit, $cases]) {
            $log[] = "== fault: {$fault}";
            try {
                $introduce();
                $changed = neg10Integrity($copy, $fault, $locked);
                $pest = neg9Pest($copy, $fault);
            } finally {
                file_put_contents($file, $original);
            }
            $red = neg10Gate($fixture, $locked, $changed['digest'], $fault);
            array_push($log, $changed['log'], $pest['log'], $red['log']);
            // Pest still exits 0 on each changed file, so only the integrity check and the gate refuse the change.
            expect($changed['exit'])->toBe(1, $changed['message'])
                ->and($changed['message'])->toStartWith($code)
                ->and($changed['digest'])->not->toBe($locked)
                ->and($pest['exit'])->toBe($pestExit, $pest['output'])
                ->and($pest['cases'])->toBe($cases)
                ->and($red['exit'])->toBe(1, $red['output'])
                ->and($red['report']['verdict'])->toBe('REJECTED')
                ->and(gateRejections($red['report']))->toBe([['subcase' => 'M11.10', 'code' => 'PROTECTED_DIGEST_CHANGED']])
                ->and($red['report']['criteria']['M11']['status'])->toBe('REJECTED');

            $restored = neg10Integrity($copy, "restored after {$fault}", $locked);
            $restoredPest = neg9Pest($copy, "restored after {$fault}");
            $restoredGate = neg10Gate($fixture, $locked, $restored['digest'], "restored after {$fault}");
            array_push($log, $restored['log'], $restoredPest['log'], $restoredGate['log']);
            expect($restored['exit'])->toBe(0, $restored['message'])
                ->and($restored['message'])->toBe('UNCHANGED')
                ->and($restored['digest'])->toBe($locked)
                ->and($restoredPest['exit'])->toBe(0, $restoredPest['output'])
                ->and($restoredPest['cases'])->toBe($green['cases'])
                ->and($restoredGate['exit'])->toBe(0, $restoredGate['output'])
                ->and($restoredGate['report']['verdict'])->toBe('ACCEPTED');
        }
        $passed = true;
    } finally {
        if (is_string($path = getenv('MOLLY_NEG10_LOG')) && $path !== '') {
            file_put_contents($path, implode("\n", [...$log, 'outcome: '.($passed ? 'PASS' : 'FAIL'), '']));
        }
        Process::fromShellCommandline('rm -rf '.escapeshellarg($copy))->run();
        gateRemoveTree($fixture['root']);
    }
});

it('rejects evidence recorded before the candidate was built', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M06.6', function (array $r) {
        $r['timestamp'] = '2026-09-27T11:59:59Z';

        return $r;
    }), 'M06.6', 'STALE_EVIDENCE', 'M06');
});

it('rejects an evidence file whose checksum no longer matches', function () {
    gateControl(fn (array $f) => file_put_contents($f['evidence'].'/M10.4/molly-ui/evidence.txt', "edited\n"), 'M10.4', 'CHECKSUM_MISMATCH', 'M10');
});

it('rejects failed tests reported as PASS', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M06.6', function (array $r) {
        $r['counts'] = ['discovered' => 3, 'passed' => 2, 'failed' => 1, 'skipped' => 0];

        return $r;
    }), 'M06.6', 'FAILED_BUT_PASS', 'M06');
});

it('rejects an outcome outside PASS, FAIL, BLOCKED, and UNVERIFIED', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M03.1', function (array $r) {
        $r['outcome'] = 'OK';

        return $r;
    }), 'M03.1', 'INVALID_OUTCOME', 'M03');
});

it('rejects a BLOCKED outcome', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M13.1', function (array $r) {
        $r['outcome'] = 'BLOCKED';

        return $r;
    }), 'M13.1', 'NOT_PASSED', 'M13');
});

it('rejects a record marked timed_out', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M09.8', function (array $r) {
        $r['timed_out'] = true;

        return $r;
    }), 'M09.8', 'TIMED_OUT', 'M09');
});

it('rejects a record that ran longer than the manifest timeout', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M01.1', function (array $r) {
        $r['duration_s'] = 301;

        return $r;
    }), 'M01.1', 'TIMED_OUT', 'M01');
});

it('rejects a command exit code that differs from the expected one', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M02.5', function (array $r) {
        $r['exit_code'] = 0;

        return $r;
    }), 'M02.5', 'EXIT_CODE_MISMATCH', 'M02');
});

it('ignores an expected exit code written by the record author', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M01.1', function (array $r) {
        $r['exit_code'] = 1;
        $r['expected_exit_code'] = 1;

        return $r;
    }), 'M01.1', 'EXIT_CODE_MISMATCH', 'M01');
});

it('rejects a declared skip reason used outside the subcases it applies to', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M09.13', function (array $r) {
        $r['counts'] = ['discovered' => 3, 'passed' => 2, 'failed' => 0, 'skipped' => 1];
        $r['skip_reasons'] = ['landlock-linux-only'];

        return $r;
    }), 'M09.13', 'UNDECLARED_SKIP', 'M09');
});

it('rejects a not-applicable claim the manifest did not declare', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M09.13', function (array $r) {
        $r['outcome'] = 'UNVERIFIED';
        $r['not_applicable'] = 'Not needed on this machine';

        return $r;
    }), 'M09.13', 'UNDECLARED_NOT_APPLICABLE', 'M09');
});

it('rejects an evidence path outside the evidence directory', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M05.1', function (array $r) {
        $r['files'][] = ['path' => '../candidate/candidate.json', 'sha256' => str_repeat('c', 64)];

        return $r;
    }), 'M05.1', 'UNSAFE_PATH', 'M05');
});

it('accepts a skip whose reason the manifest declared', function () {
    $fixture = gateFixture();
    try {
        gateDeclaredSkips($fixture);
        $result = gateRun($fixture);
        $record = collect(json_decode(file_get_contents($fixture['evidence'].'/index.json'), true)['records'])->firstWhere('subcase', 'M10.3');

        expect($result['exit'])->toBe(0, $result['output'])
            ->and($record['counts'])->toBe(['discovered' => 2222, 'passed' => 2199, 'failed' => 0, 'skipped' => 23])
            ->and(gateRejections($result['report']))->toBe([]);
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

test('M11.7 rejects a mandatory test skipped in junit while the declared keys stay listed', function () {
    // RC10 M11.7 replayed this on the real M10.3 evidence and the gate accepted it.
    gateControl(function (array $f) {
        $path = $f['evidence'].'/M10.3/junit-macos.xml';
        $junit = file_get_contents($path);
        $case = sprintf('file="%s::%s"/>', GATE_REMOTE_CLIENT_CASE[0], htmlspecialchars(GATE_REMOTE_CLIENT_CASE[1]));
        expect($junit)->toContain($case);
        file_put_contents($path, str_replace($case, substr($case, 0, -2).'><skipped/></testcase>', $junit));
        gateEditRecord($f, 'M10.3', function (array $r) {
            $r['counts']['passed']--;
            $r['counts']['skipped']++;

            return $r;
        });
        gateRehash($f, 'M10.3');
    }, 'M10.3', 'UNDECLARED_SKIP', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

test('M11.7 rejects declared skips when the record lists only one of their keys', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M10.3', function (array $r) {
        $r['skip_reasons'] = ['landlock-linux-only'];

        return $r;
    }), 'M10.3', 'UNDECLARED_SKIP', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('accepts the suite skips the CI lanes of M10.1 and the whole-suite control of M11.4 declare', function () {
    $fixture = gateFixture();
    try {
        gateDeclaredSkips($fixture, 'M10.1', macos: false);
        gateDeclaredSkips($fixture, 'M11.4');
        // A negative control counts its checks, not the tests in the suite junit files it keeps.
        gateEditRecord($fixture, 'M11.4', function (array $r) {
            $r['counts'] = ['discovered' => 7, 'passed' => 7, 'failed' => 0, 'skipped' => 0];

            return $r;
        });
        $result = gateRun($fixture);

        expect($result['exit'])->toBe(0, $result['output'])
            ->and(gateRejections($result['report']))->toBe([]);
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

it('rejects the same suite skips under a subcase the keys do not name', function () {
    gateControl(fn (array $f) => gateDeclaredSkips($f, 'M10.2', macos: false), 'M10.2', 'UNDECLARED_SKIP', 'M10');
});

it('accepts the container tests skipped on Linux, where Landlock is the sandbox', function () {
    $fixture = gateFixture();
    try {
        gateDeclaredSkips($fixture);
        $linux = file_get_contents($fixture['evidence'].'/M10.3/linux-8.3/junit.xml');
        $result = gateRun($fixture);

        expect(preg_match_all('#ContainerIsolationTest\.php::[^"]*"><skipped/>#', $linux))->toBe(9)
            ->and($result['exit'])->toBe(0, $result['output'])
            ->and(gateRejections($result['report']))->toBe([]);
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

it('rejects a container test skipped on macOS, where the record proves the container', function () {
    gateControl(function (array $f) {
        $path = $f['evidence'].'/M10.3/junit-macos.xml';
        $junit = file_get_contents($path);
        [$file, $name] = gateDeclaredCases('container-image-absent', false)[0];
        $case = sprintf('file="%s::%s"/>', $file, htmlspecialchars($name));
        expect($junit)->toContain($case);
        file_put_contents($path, str_replace($case, substr($case, 0, -2).'><skipped/></testcase>', $junit));
        gateEditRecord($f, 'M10.3', function (array $r) {
            $r['counts']['passed']--;
            $r['counts']['skipped']++;

            return $r;
        });
        gateRehash($f, 'M10.3');
    }, 'M10.3', 'UNDECLARED_SKIP', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('rejects a PHP 8.3 skip in a run recorded on PHP 8.4', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M10.3', function (array $r) {
        $r['test_runs'][1]['php'] = '8.4.26';

        return $r;
    }), 'M10.3', 'UNDECLARED_SKIP', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('rejects a Landlock skip in a run recorded on Linux', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M10.3', function (array $r) {
        $r['test_runs'][0]['os_family'] = 'Linux';

        return $r;
    }), 'M10.3', 'UNDECLARED_SKIP', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('rejects a conditional skip in a junit file with no recorded environment', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M10.3', function (array $r) {
        unset($r['test_runs']);

        return $r;
    }), 'M10.3', 'UNDECLARED_SKIP', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('rejects more skipped tests than the junit files name', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M10.3', function (array $r) {
        $r['counts']['passed']--;
        $r['counts']['skipped']++;

        return $r;
    }), 'M10.3', 'UNDECLARED_SKIP', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('rejects fewer skipped tests than the junit files mark', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M10.3', function (array $r) {
        $r['counts']['passed']++;
        $r['counts']['skipped']--;

        return $r;
    }), 'M10.3', 'SKIP_COUNT_MISMATCH', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('sets the 048ad82 baseline of 1111 discovered tests for M10.3', function () {
    expect(gateBaseline('M10.3'))->toBe(1111);
});

it('rejects an M10.3 suite run that discovers fewer tests than the baseline', function () {
    gateControl(function (array $f) {
        // Drop one passing test from the Linux run: 1110 discovered, one below the baseline.
        $path = $f['evidence'].'/M10.3/linux-8.3/junit.xml';
        $case = '    <testcase name="it passes suite check 1" file="tests/Feature/ExampleTest.php::it passes suite check 1"/>'."\n";
        $junit = file_get_contents($path);
        expect($junit)->toContain($case);
        file_put_contents($path, str_replace($case, '', $junit));
        gateEditRecord($f, 'M10.3', function (array $r) {
            $r['counts']['discovered']--;
            $r['counts']['passed']--;

            return $r;
        });
        gateRehash($f, 'M10.3');
    }, 'M10.3', 'BELOW_BASELINE', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('rejects an M10.3 record that lists no junit file to count', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M10.3', function (array $r) {
        $r['files'] = array_values(array_filter($r['files'], fn (array $file) => ! str_ends_with($file['path'], '.xml')));

        return $r;
    }), 'M10.3', 'BELOW_BASELINE', 'M10');
});

it('rejects an M10.3 discovered count that the junit files do not hold', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M10.3', function (array $r) {
        $r['counts']['discovered']++;
        $r['counts']['passed']++;

        return $r;
    }), 'M10.3', 'DISCOVERY_MISMATCH', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('rejects M10.3 suite runs of one candidate that discover different counts', function () {
    gateControl(function (array $f) {
        // The Linux run gains a test the macOS run does not have. Both stay above the baseline.
        $path = $f['evidence'].'/M10.3/linux-8.3/junit.xml';
        $case = '    <testcase name="it passes suite check 1" file="tests/Feature/ExampleTest.php::it passes suite check 1"/>'."\n";
        $junit = file_get_contents($path);
        expect($junit)->toContain($case);
        file_put_contents($path, str_replace($case, $case.str_replace('check 1"', 'check 0"', $case), $junit));
        gateEditRecord($f, 'M10.3', function (array $r) {
            $r['counts']['discovered']++;
            $r['counts']['passed']++;

            return $r;
        });
        gateRehash($f, 'M10.3');
    }, 'M10.3', 'DISCOVERY_MISMATCH', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('rejects a skip_reasons key the manifest declares for another subcase', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M10.3', function (array $r) {
        $r['skip_reasons'][] = 'no-application-source-index';

        return $r;
    }), 'M10.3', 'UNDECLARED_SKIP', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('rejects test_runs that name a file the record does not list', function () {
    gateControl(fn (array $f) => gateEditRecord($f, 'M10.3', function (array $r) {
        $r['test_runs'][] = ['junit' => 'M10.3/linux-8.5/junit.xml', 'os_family' => 'Linux', 'php' => '8.5.10'];

        return $r;
    }), 'M10.3', 'MALFORMED_RECORD', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

it('rejects a listed XML file the gate cannot parse for skipped tests', function () {
    gateControl(function (array $f) {
        file_put_contents($f['evidence'].'/M10.3/junit-macos.xml', '<testsuites><testsuite>');
        gateRehash($f, 'M10.3');
    }, 'M10.3', 'MALFORMED_RECORD', 'M10', fn (array $f) => gateDeclaredSkips($f));
});

test('M01.5 rejects a launch claim that maps to no test and no subcase', function () {
    gateControl(fn (array $f) => gateEditClaims($f, function (array $claims) {
        $claims['claims'][] = ['id' => 'C003', 'text' => 'Molly runs on Windows', 'tests' => [], 'subcases' => []];

        return $claims;
    }), 'M01.5', 'UNMAPPED_CLAIM', 'M01');
});

test('M01.5 names each unmapped launch claim in the rejection', function () {
    $fixture = gateFixture();
    try {
        gateEditClaims($fixture, function (array $claims) {
            $claims['claims'][] = ['id' => 'C003', 'text' => 'Molly runs on Windows', 'tests' => [], 'subcases' => []];
            $claims['claims'][] = ['id' => 'C004', 'text' => 'Molly opens pull requests', 'tests' => [['file' => 'tests/Feature/ExampleTest.php', 'name' => '']]];

            return $claims;
        });
        $result = gateRun($fixture);
        $row = array_column($result['report']['criteria']['M01']['subcases'], null, 'id')['M01.5'];

        expect($result['exit'])->toBe(1, $result['output'])
            ->and($row['reasons'])->toBe([
                ['code' => 'UNMAPPED_CLAIM', 'detail' => 'C003 maps to no test and no manifest subcase'],
                ['code' => 'UNMAPPED_CLAIM', 'detail' => 'C004 maps to no test and no manifest subcase'],
            ]);
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

test('M01.5 rejects a launch claim mapped to a subcase the manifest does not have', function () {
    gateControl(fn (array $f) => gateEditClaims($f, function (array $claims) {
        $claims['claims'][1]['subcases'] = ['M02.1', 'M15.1'];

        return $claims;
    }), 'M01.5', 'STALE_CLAIM', 'M01');
});

test('M01.5 rejects claims evidence with no claims', function () {
    gateControl(fn (array $f) => gateEditClaims($f, fn (array $claims) => ['claims' => []] + $claims), 'M01.5', 'MALFORMED_CLAIMS', 'M01');
});

test('M01.5 rejects claims evidence under another schema', function () {
    gateControl(fn (array $f) => gateEditClaims($f, fn (array $claims) => ['schema' => 'molly.acceptance-claims/0'] + $claims), 'M01.5', 'MALFORMED_CLAIMS', 'M01');
});

test('M01.5 rejects claims evidence that is not JSON', function () {
    gateControl(fn (array $f) => gateEditClaims($f, fn (array $claims) => "every claim is mapped\n"), 'M01.5', 'MALFORMED_CLAIMS', 'M01');
});

test('M01.5 rejects two launch claims that share an id', function () {
    gateControl(fn (array $f) => gateEditClaims($f, function (array $claims) {
        $claims['claims'][1]['id'] = 'C001';

        return $claims;
    }), 'M01.5', 'MALFORMED_CLAIMS', 'M01');
});

it('rejects a candidate artifact that does not match candidate.json', function () {
    $fixture = gateFixture();
    try {
        $candidate = json_decode(file_get_contents($fixture['candidate']), true);
        file_put_contents(dirname($fixture['candidate']).'/'.$candidate['artifact'], 'rebuilt bytes');
        $result = gateRun($fixture);

        expect($result['exit'])->toBe(1)
            ->and(array_column($result['report']['errors'], 'code'))->toContain('CANDIDATE_ARTIFACT_MISMATCH');
    } finally {
        gateRemoveTree($fixture['root']);
    }
});

it('exits 2 when the evidence index cannot be read', function () {
    $fixture = gateFixture();
    try {
        unlink($fixture['evidence'].'/index.json');
        $result = gateRun($fixture);

        expect($result['exit'])->toBe(2)
            ->and($result['output'])->toContain('evidence index not found');
    } finally {
        gateRemoveTree($fixture['root']);
    }
});
