<?php

use Illuminate\Support\Facades\Artisan;
use PHPUnit\Framework\AssertionFailedError;
use Sifrious\Molly\Actions\SeamWorkflow;
use Sifrious\Molly\Mcp\MollySeamRead;
use Sifrious\Molly\Mcp\MollyServer;
use Sifrious\Molly\Seams\HttpTestAdapter;
use Sifrious\Molly\Seams\InstructionPacks;
use Sifrious\Molly\Seams\PackFiles;
use Sifrious\Molly\Seams\SeamCoverage;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraphRecords;

require_once __DIR__.'/../Support/SeamFixtures.php';

/** @return array{0: array, 1: array, 2: string, 3: list<array>} The bundled catalogue, coverage file, catalogue blob hash and pack manifests. */
function coverageInputs(): array
{
    $packs = app(InstructionPacks::class);

    return [$packs->catalogue(), $packs->coverage(), $packs->catalogueBlob(), $packs->bundledManifests()];
}

function coverageProjection(?array $catalogue = null, ?array $coverage = null, ?string $blob = null, ?array $packs = null): array
{
    [$bundledCatalogue, $bundledCoverage, $bundledBlob, $bundledPacks] = coverageInputs();

    return SeamCoverage::project($catalogue ?? $bundledCatalogue, $coverage ?? $bundledCoverage, $blob ?? $bundledBlob, $packs ?? $bundledPacks);
}

/** @return list<string> Each finding of one check as "id reason". */
function coverageFindings(array $coverage, string $check): array
{
    return array_map(fn (array $finding): string => $finding['id'].' '.$finding['reason'], $coverage['checks'][$check]['findings']);
}

/** @return list<string> Every finding of every check as "check: id reason". */
function allCoverageFindings(array $coverage): array
{
    return array_merge([], ...array_map(fn (string $check): array => array_map(fn (string $finding): string => $check.': '.$finding,
        coverageFindings($coverage, $check)), SeamCoverage::CHECKS));
}

function coverageCell(array $coverage, string $id): array
{
    $cells = array_values(array_filter($coverage['cells'], fn (array $cell): bool => $cell['id'] === $id));
    expect($cells)->toHaveCount(1, "Expected one cell {$id}.");

    return $cells[0];
}

/** Change one catalogue row the way an unreviewed catalogue edit would, leaving the coverage file as it is. */
function catalogueWithRow(array $catalogue, string $id, ?callable $change): array
{
    $catalogue['seams'] = array_values(array_filter(array_map(fn (array $row): ?array => $row['source_guide_id'] !== $id ? $row : ($change === null ? null : $change($row)), $catalogue['seams'])));

    return $catalogue;
}

function coverageWithEntry(array $coverage, string $list, string $id, callable $change): array
{
    $coverage[$list] = array_map(fn (array $entry): array => $entry['id'] === $id ? $change($entry) : $entry, $coverage[$list]);

    return $coverage;
}

/** Change one variant record in a bundled pack's conformance file, or remove it when the change returns null. */
function packsWithRecord(array $packs, string $pack, string $id, ?callable $change): array
{
    return array_map(function (array $manifest) use ($pack, $id, $change): array {
        if ($manifest['id'] === $pack) {
            $manifest['conformance']['variants'] = array_values(array_filter(array_map(
                fn (array $record): ?array => $record['id'] === $id ? ($change === null ? null : $change($record)) : $record,
                $manifest['conformance']['variants'])));
        }

        return $manifest;
    }, $packs);
}

/** @return list<string> Each evidence record of one cell as "id status". */
function cellEvidence(array $coverage, string $id): array
{
    return array_map(fn (array $record): string => $record['id'].' '.$record['status'], coverageCell($coverage, $id)['evidence']);
}

it('projects one cell per catalogue row and language, and every coverage check passes against the frozen catalogue', function () {
    $catalogue = app(InstructionPacks::class)->catalogue();
    $bytes = file_get_contents(dirname(__DIR__, 2).'/resources/seams/catalogue.json');
    $coverage = app(SeamWorkflow::class)->handle(['operation' => 'coverage']);

    foreach (SeamCoverage::CHECKS as $check) {
        expect($coverage['checks'][$check])->toBe(['status' => 'pass', 'findings' => []], $check);
    }
    expect(array_keys($coverage))->toBe(['digest', 'schema_version', 'version', 'status', 'catalogue', 'checks', 'counts', 'families', 'queues'])
        ->and($coverage['status'])->toBe('pass')
        ->and($coverage['counts'])->toMatchArray(['rows' => 155, 'core' => 68, 'ecosystem' => 87, 'languages' => 4, 'cells' => 620])
        ->and($coverage['counts']['disposition'])->toBe(['native' => 152, 'composed' => 0, 'partial' => 0, 'no_equivalent' => 0, 'not_applicable' => 0, 'unknown' => 468])
        ->and($coverage['counts']['mapping'])->toBe(['mapped' => 152, 'candidate' => 4, 'unmapped' => 464])
        ->and($coverage['counts']['implementation'])->toBe(['executable' => 2, 'pending_adapter' => 153, 'not_implemented' => 465])
        ->and($coverage['counts']['verification'])->toBe(['NOT_RUN' => 618, 'covered_by_local_fixture_tests' => 2])
        // The frozen digest is the seam graph's catalogue source digest, so both projections bind to one catalogue.
        ->and($coverage['catalogue']['sha256'])->toBe(SeamGraphRecords::digest($catalogue))
        ->and($coverage['catalogue']['blob'])->toBe(sha1('blob '.strlen($bytes)."\0".$bytes))
        ->and($coverage['catalogue']['frozen'])->toBe(['sha256' => $coverage['catalogue']['sha256'], 'blob' => '42b0c0fbe370c629e3ace7f689ed1db51b0230aa',
            'commit' => '862906712fdc0663ce14d2b58fa8ddc2129d0b5f', 'commit_checked' => false]);
    foreach (array_keys(SeamCoverage::LANGUAGES) as $language) {
        expect(array_sum($coverage['counts']['by_language'][$language]['disposition']))->toBe(155, $language);
    }
});

it('keeps every catalogue ID, guide link, upstream test, ticket and pack ID', function () {
    $catalogue = app(InstructionPacks::class)->catalogue();
    $seams = array_column(coverageProjection()['seams'], null, 'id');

    expect($seams)->toHaveCount(155);
    foreach ($catalogue['seams'] as $row) {
        $seam = $seams[$row['source_guide_id']];
        expect($seam['name'])->toBe($row['name'])
            ->and($seam['guide_url'])->toBe($row['guide_url'])
            ->and($seam['upstream_test'])->toBe($row['upstream_test'])
            ->and($seam['tickets'])->toBe(['parent' => $row['parent'], 'generator' => $row['generator'], 'verification' => $row['verification']])
            ->and($seam['core'])->toBe(in_array('package:laravel/framework', $row['labels'], true))
            ->and($seam['families'])->not->toBe([])
            ->and($seam['platforms'])->not->toBe([]);
    }
    expect(array_filter(array_column($seams, 'packs', 'id')))->toBe(['MME-6433' => ['laravel-framework/controllers'], 'MME-6444' => ['laravel-framework/commands']]);
});

it('gives every cell an issue owner, a rationale, a family, and a version, reference and native capability or an evidence gap', function () {
    foreach (coverageProjection()['cells'] as $cell) {
        expect(array_keys($cell))->toBe(['id', 'source_guide_id', 'language', 'families', 'disposition', 'mapping', 'implementation', 'verification',
            'evidence', 'owner', 'rationale', 'variant', 'native_capability', 'upstream_reference', 'evidence_gap', 'decided_in', 'source', 'recorded_against',
            'stale', 'next_action', 'tracked_by'])
            ->and($cell['owner'])->toMatch('/\AMME-[0-9]+\z/')
            ->and(trim($cell['rationale']))->not->toBe('')
            ->and($cell['families'])->not->toBe([])
            ->and($cell['upstream_reference'] ?? $cell['evidence_gap'])->not->toBeNull($cell['id'])
            ->and($cell['variant']['version'] ?? $cell['evidence_gap'])->not->toBeNull($cell['id'])
            ->and($cell['native_capability'] ?? $cell['evidence_gap'])->not->toBeNull($cell['id']);
    }
});

it('claims no Rust, Go or Java equivalent and gives unadjudicated cells to the family expansion issue', function () {
    $coverage = coverageProjection();
    $others = array_filter($coverage['cells'], fn (array $cell): bool => $cell['language'] !== 'php');
    $adjudicated = array_column(array_filter($others, fn (array $cell): bool => $cell['source'] === 'adjudication'), 'owner', 'id');
    ksort($adjudicated);

    expect(array_unique(array_column($others, 'disposition')))->toBe(['unknown'])
        ->and(array_unique(array_column($others, 'implementation')))->toBe(['not_implemented'])
        ->and(array_unique(array_column($others, 'verification')))->toBe(['NOT_RUN'])
        ->and($adjudicated)->toBe(array_fill_keys(['MME-6433/go', 'MME-6433/java', 'MME-6433/rust', 'MME-6444/go', 'MME-6444/java', 'MME-6444/rust'], 'MME-9410'))
        ->and(array_count_values(array_column($others, 'owner')))->toBe(['MME-9411' => 459, 'MME-9410' => 6])
        ->and(coverageCell($coverage, 'MME-6421/rust'))->toMatchArray(['disposition' => 'unknown', 'mapping' => 'unmapped', 'owner' => 'MME-9411',
            'source' => 'none', 'variant' => null, 'upstream_reference' => null, 'evidence_gap' => 'No upstream Rust reference is recorded.',
            'next_action' => 'adjudicate', 'tracked_by' => 'MME-9411'])
        ->and(coverageCell($coverage, 'MME-6433/rust'))->toMatchArray(['disposition' => 'unknown', 'mapping' => 'candidate', 'decided_in' => 'MME-9408',
            'upstream_reference' => 'https://docs.rs/axum/latest/axum/handler/index.html', 'next_action' => 'adjudicate', 'tracked_by' => 'MME-9410'])
        ->and(coverageCell($coverage, 'MME-6433/rust')['variant'])->toBe(['id' => 'rust:axum:unspecified:unpinned:any', 'language' => 'rust',
            'framework' => 'axum', 'runtime' => null, 'version' => null, 'platforms' => ['any'], 'pack' => null])
        ->and(coverageCell($coverage, 'MME-6444/go'))->toMatchArray(['mapping' => 'unmapped', 'variant' => null, 'tracked_by' => 'MME-9410']);
});

it('attaches each bundled pack\'s conformance records to its cells, and only the PHP variant with an executable pack passes', function () {
    $coverage = coverageProjection();
    $evidence = array_merge(...array_column($coverage['cells'], 'evidence'));
    $passes = array_filter($evidence, fn (array $record): bool => $record['status'] === 'PASS');

    expect(cellEvidence($coverage, 'MME-6433/php'))->toBe(['php:laravel-12:pest NOT_RUN', 'php:laravel-13:pest PASS'])
        ->and(cellEvidence($coverage, 'MME-6433/rust'))->toBe(['rust:axum:tower NOT_RUN', 'rust:laravel-rust NOT_RUN'])
        ->and(cellEvidence($coverage, 'MME-6433/go'))->toBe(['go:laravel-go BLOCKED', 'go:net-http:httptest BLOCKED'])
        ->and(cellEvidence($coverage, 'MME-6433/java'))->toBe(['java:spring-mvc:mockmvc BLOCKED'])
        ->and(cellEvidence($coverage, 'MME-6444/rust'))->toBe(['rust:clap NOT_RUN', 'rust:laravel-rust NOT_RUN'])
        ->and(cellEvidence($coverage, 'MME-6444/php'))->toBe(['php:laravel-12:pest NOT_RUN', 'php:laravel-13:pest PASS'])
        ->and(coverageCell($coverage, 'MME-6421/php')['evidence'])->toBe([])
        ->and(array_values(array_unique(array_column($passes, 'language'))))->toBe(['php'])
        ->and(array_values(array_unique(array_column($passes, 'pack'))))->toEqualCanonicalizing(['laravel-framework/controllers', 'laravel-framework/commands'])
        ->and(array_unique(array_column($evidence, 'stale')))->toBe([false]);
    foreach ($evidence as $record) {
        // A record that did not run names its blocker and claims no command, exit code, artifact or invariant.
        if ($record['status'] !== 'PASS') {
            expect($record)->toMatchArray(['revision' => null, 'command' => null, 'exit_code' => null, 'artifact_sha256' => null, 'invariants' => [], 'steps' => []])
                ->and($record['status'])->toBeIn(['BLOCKED', 'NOT_RUN'])
                ->and(trim($record['blocker']))->not->toBe('')
                // The published records name no path on the machine that recorded them.
                ->and($record['blocker'].$record['limitation'])->not->toContain('~/')->not->toContain('/Users/');
        }
    }
    // Recording evidence changes no disposition or verification state: a blocked Rust candidate is still unknown and NOT_RUN.
    expect(coverageCell($coverage, 'MME-6433/rust'))->toMatchArray(['disposition' => 'unknown', 'verification' => 'NOT_RUN', 'next_action' => 'adjudicate']);
});

it('keeps the shared contract the PHP tests run and the record it proved bound to the same digests', function (string $seam, string $row) {
    $manifest = array_values(array_filter(coverageInputs()[3], fn (array $pack): bool => $pack['id'] === 'laravel-framework/'.$seam))[0];
    $record = conformancePhpRecord($seam);

    expect($manifest['conformance'])->toBe(seamConformance($seam))
        ->and($manifest['conformance']['source_guide_id'])->toBe($row)
        ->and($record['revision']['pack_sha256'])->toBe($manifest['digest'])
        ->and($record['revision']['contract_sha256'])->toBe(hash('sha256', app(PackFiles::class)->canonical($manifest['conformance']['contract'])))
        ->and($record['steps'][1])->toMatchArray(['step' => 'pre', 'state' => 'PASS', 'classification' => 'missing_behavior'])
        ->and(array_column($record['steps'], 'step'))->toBe(['harness', 'pre', 'lock', 'lock', 'implementation', 'post', 'sensitivity', 'cleanup', 'handoff'])
        ->and(array_column($record['steps'], 'state'))->toBe(['PASS', 'PASS', 'REVIEW_REQUIRED', 'PASS', 'PASS', 'PASS', 'PASS', 'PASS', 'PASS']);
})->with([['controllers', 'MME-6433'], ['commands', 'MME-6444']]);

it('refuses a conformance record that passes without an executable adapter, is incomplete, or names what the file does not define', function () {
    $packs = coverageInputs()[3];
    $controllers = 'laravel-framework/controllers';
    $php = conformancePhpRecord('controllers');
    $packs = packsWithRecord($packs, $controllers, 'rust:axum:tower', fn (array $record): array => [...$php, 'id' => 'rust:axum:tower', 'language' => 'rust']);
    $packs = packsWithRecord($packs, $controllers, 'go:net-http:httptest', fn (array $record): array => [...$record, 'blocker' => ' ']);
    $packs = packsWithRecord($packs, $controllers, 'java:spring-mvc:mockmvc', fn (array $record): array => [...$record, 'status' => 'SKIPPED']);
    $packs = packsWithRecord($packs, $controllers, 'go:laravel-go', fn (array $record): array => [...$record, 'language' => 'kotlin', 'invariants' => ['fast']]);
    $packs = packsWithRecord($packs, 'laravel-framework/commands', conformancePhpRecord('commands')['id'], fn (array $record): array => [...$record, 'artifact_sha256' => null]);
    $packs = packsWithRecord($packs, 'laravel-framework/commands', 'rust:clap', function (array $record): array {
        unset($record['limitation']);

        return $record;
    });
    $packs = array_map(function (array $manifest): array {
        if ($manifest['id'] === 'laravel-framework/commands') {
            $manifest['conformance']['variants'][] = array_values(array_filter($manifest['conformance']['variants'], fn (array $record): bool => $record['id'] === 'php:laravel-12:pest'))[0];
        }

        return $manifest;
    }, $packs);
    $coverage = coverageProjection(packs: $packs);

    expect(coverageFindings($coverage, 'unsupported_values'))->toBe([
        'laravel-framework/commands/php:laravel-13:pest evidence_incomplete', 'laravel-framework/commands/rust:clap field_missing',
        'laravel-framework/commands/rust:clap limitation_missing', 'laravel-framework/controllers/go:laravel-go invariant_undefined',
        'laravel-framework/controllers/go:laravel-go language_unsupported', 'laravel-framework/controllers/go:net-http:httptest blocker_required',
        'laravel-framework/controllers/java:spring-mvc:mockmvc evidence_status_unsupported', 'laravel-framework/controllers/rust:axum:tower executed_without_adapter'])
        ->and(coverageFindings($coverage, 'duplicate_ids'))->toBe(['laravel-framework/commands/php:laravel-12:pest evidence_duplicate'])
        // A refused record is never used, so the Rust cell shows no pass and the commands PHP cell keeps only the Laravel 12 record.
        ->and(cellEvidence($coverage, 'MME-6433/rust'))->toBe(['rust:laravel-rust NOT_RUN'])
        ->and(cellEvidence($coverage, 'MME-6433/java'))->toBe([])
        ->and(cellEvidence($coverage, 'MME-6444/php'))->toBe(['php:laravel-12:pest NOT_RUN'])
        ->and($coverage['status'])->toBe('fail');
});

/** The executed PHP record checked in to one bundled pack's conformance file, looked up by status, not by the installed Laravel major. */
function conformancePhpRecord(string $seam): array
{
    return seamConformanceRecordedPhp($seam) ?? throw new RuntimeException("The {$seam} conformance file has no executed PHP record.");
}

it('keeps one executed PHP record per file, and on the recorded lane names it for the installed Laravel major and PHP minor', function (string $seam) {
    $executed = array_filter(seamConformance($seam)['variants'], fn (array $variant): bool => $variant['language'] === 'php' && in_array($variant['status'], ['PASS', 'FAIL'], true));

    expect($executed)->toHaveCount(1);
    $recorded = conformancePhpRecord($seam);
    if (! seamConformanceOnRecordedLane($recorded)) {
        $this->markTestSkipped('Off the recorded lane: this run is '.seamConformancePhpVariant().' on PHP '.seamConformancePhpMinor()
            .", the record is {$recorded['id']} on PHP {$recorded['revision']['php']}. SeamExecutionTest compares the lane-free fields.");
    }
    expect(array_column($executed, 'id'))->toBe([seamConformancePhpVariant()])
        ->and($recorded['revision']['php'])->toBe(seamConformancePhpMinor());
})->with(['controllers', 'commands']);

it('maps every declared invariant to an assertion, a recorded step, or a named reason that nothing asserts it', function (string $seam) {
    $mapped = [...array_keys(SEAM_CONFORMANCE_TEST_ASSERTIONS), ...SEAM_CONFORMANCE_STEP_INVARIANTS, ...array_keys(SEAM_CONFORMANCE_UNASSERTED_INVARIANTS)];

    expect(array_values(array_diff(array_column(seamConformance($seam)['invariants'], 'id'), $mapped)))->toBe([])
        ->and(count($mapped))->toBe(count(array_unique($mapped)));
})->with(['controllers', 'commands']);

it('compares only lane-free fields when the checked-in record is another Laravel major or PHP minor', function () {
    $path = sys_get_temp_dir().'/molly-conformance-'.bin2hex(random_bytes(6)).'.json';
    $file = seamConformance('commands');
    $record = conformancePhpRecord('commands');
    // The checked-in record as another lane would write it, with its own failure wording.
    $other = [...$record, 'id' => 'php:laravel-12:pest', 'revision' => [...$record['revision'], 'php' => '8.3', 'packages' => [...$record['revision']['packages'], 'laravel/framework' => 'v12.62.0']],
        'steps' => array_map(fn (array $step): array => [...$step, 'processes' => array_map(fn (array $process): array => [...$process,
            'failed' => array_map(fn (array $failed): array => [...$failed, 'message' => 'Worded by another release.'], $process['failed'])], $step['processes'])], $record['steps'])];
    $file['variants'] = [$other, ...array_values(array_filter($file['variants'], fn (array $variant): bool => $variant['id'] !== $record['id'] && $variant['id'] !== $other['id']))];
    file_put_contents($path, json_encode($file));
    try {
        expect(seamConformanceOnRecordedLane(seamConformanceRecordedPhp('commands', $path)))->toBeFalse()
            ->and(fn () => assertSeamConformanceRecord('commands', $record, $path))->not->toThrow(AssertionFailedError::class)
            ->and(fn () => assertSeamConformanceRecord('commands', [...$record, 'exit_code' => 1], $path))
            ->toThrow(AssertionFailedError::class, 'On another lane only the lane-free fields are compared');
    } finally {
        unlink($path);
    }
});

it('claims a PHP invariant only when the generated test asserts it or the recorded steps show it', function () {
    $file = seamConformance('controllers');
    $record = conformancePhpRecord('controllers');
    $test = "<?php\n\n".app(HttpTestAdapter::class)->renderCase($file['contract']['cases'][0]);
    $steps = fn (string $id, Closure $change): array => array_map(fn (array $step): array => $step['step'] === $id ? $change($step) : $step, $record['steps']);

    expect(seamConformanceInvariants($file, $test, $record['steps']))->toBe($record['invariants'])
        ->and(seamConformanceInvariants($file, str_replace('->assertExactJson(', '->assertJson(', $test), $record['steps']))->not->toContain('exact-json')
        ->and(seamConformanceInvariants($file, $test."\n\$response->assertHeader('Content-Type', 'application/json');", $record['steps']))->toContain('json-content-type')
        ->and(seamConformanceInvariants($file, $test, $steps('pre', fn (array $step): array => [...$step, 'classification' => 'harness_error'])))
        ->not->toContain('baseline-assertion-failure')
        ->and(seamConformanceInvariants($file, $test, $steps('sensitivity', fn (array $step): array => [...$step, 'processes' => array_map(
            fn (array $process): array => [...$process, 'failed' => array_map(fn (array $failed): array => [...$failed, 'test' => 'it seam other: case'], $process['failed'])],
            $step['processes'])])))->not->toContain('targeted-sensitivity');
});

it('refuses a hand-edited executed record that its pack, Laravel major and run do not support', function (Closure $fabricate, string $id, array $reasons) {
    $packs = packsWithRecord(coverageInputs()[3], 'laravel-framework/commands', $id, fn (array $record): array => $fabricate(conformancePhpRecord('commands')));
    $coverage = coverageProjection(packs: $packs);
    $language = explode(':', $id)[0];

    expect(coverageFindings($coverage, 'unsupported_values'))->toBe(array_map(fn (string $reason): string => 'laravel-framework/commands/'.$id.' '.$reason, $reasons))
        ->and(array_column(coverageCell($coverage, 'MME-6444/'.$language)['evidence'], 'id'))->not->toContain($id)
        ->and($coverage['status'])->toBe('fail');
})->with([
    // The 13.x run copied under the Laravel 12 ID.
    'l12pass' => [fn (array $php): array => [...$php, 'id' => 'php:laravel-12:pest', 'limitation' => 'fabricated'], 'php:laravel-12:pest', ['framework_version_mismatch']],
    // A pass with a failing exit code, no step results, no invariants, no packages and another pack.
    'hollowpass' => [fn (array $php): array => [...$php, 'id' => 'php:laravel-12:pest', 'exit_code' => 1, 'steps' => [[]], 'invariants' => [],
        'revision' => [...$php['revision'], 'packages' => [], 'pack' => 'nope', 'pack_version' => '9.9.9']], 'php:laravel-12:pest',
        ['evidence_incomplete', 'framework_version_mismatch', 'pack_version_mismatch', 'pass_exit_nonzero', 'revision_pack_mismatch', 'steps_incomplete']],
    // The PHP evidence copied onto a Rust variant as a failure.
    'rustfail' => [fn (array $php): array => [...$php, 'id' => 'rust:clap', 'language' => 'rust', 'framework' => 'clap', 'status' => 'FAIL'], 'rust:clap', ['executed_without_adapter']],
]);

it('reports an unreadable, unknown or malformed conformance file for its pack and still projects the rest', function (array|string $file, string $reason, mixed $observed) {
    // A string stands for the read error InstructionPacks returns when the file is not a readable JSON object.
    $packs = array_map(fn (array $manifest): array => $manifest['id'] === 'laravel-framework/commands'
        ? [...$manifest, 'conformance' => is_array($file) ? $file : null, 'conformance_error' => is_string($file) ? $file : null] : $manifest, coverageInputs()[3]);
    $coverage = coverageProjection(packs: $packs);
    $finding = array_values(array_filter($coverage['checks']['unsupported_values']['findings'], fn (array $finding): bool => $finding['id'] === 'laravel-framework/commands'));

    expect(allCoverageFindings($coverage))->toBe(['unsupported_values: laravel-framework/commands '.$reason])
        ->and($finding[0]['observed'])->toBe($observed)
        ->and(array_merge(...array_map(fn (string $language): array => coverageCell($coverage, 'MME-6444/'.$language)['evidence'], ['php', 'rust', 'go', 'java'])))->toBe([])
        ->and(cellEvidence($coverage, 'MME-6433/php'))->toBe(['php:laravel-12:pest NOT_RUN', 'php:laravel-13:pest PASS'])
        ->and($coverage['counts']['cells'])->toBe(620);
})->with([
    'unreadable JSON' => ['INSTRUCTION_PACK_INVALID: The instruction file contains invalid JSON.', 'conformance_invalid', 'INSTRUCTION_PACK_INVALID: The instruction file contains invalid JSON.'],
    'no schema version' => [['source_guide_id' => 'MME-6444', 'variants' => 'x'], 'conformance_schema_unsupported', null],
    'later schema version' => [fn () => [...seamConformance('commands'), 'schema_version' => 2], 'conformance_schema_unsupported', 2],
    'variants not a list' => [fn () => [...seamConformance('commands'), 'variants' => 'x'], 'conformance_invalid', ['variants']],
    'variant not an object' => [fn () => [...seamConformance('commands'), 'variants' => [...seamConformance('commands')['variants'], 'x']], 'conformance_invalid', ['variants']],
    'invariant without a statement' => [fn () => [...seamConformance('commands'), 'invariants' => [['id' => 'exact-exit']]], 'conformance_invalid', ['invariants']],
    'no contract' => [fn () => array_diff_key(seamConformance('commands'), ['contract' => true]), 'conformance_invalid', ['contract']],
]);

/**
 * The bundled variants of a conformance file that conformanceCopyOnLane() keeps for the given lane ID. A bundled entry with
 * that ID is dropped unless it is the executed record, which conformanceCopyOnLane() renames to the lane.
 *
 * @return list<array<string, mixed>>
 */
function conformanceVariantsKeptOnLane(string $seam, string $id): array
{
    $recorded = conformancePhpRecord($seam);

    return array_values(array_filter(seamConformance($seam)['variants'], fn (array $variant): bool => $variant['id'] !== $id || $variant['id'] === $recorded['id']));
}

/**
 * A temporary copy of a bundled conformance file whose executed PHP record names the given lane, with $change applied to
 * its variants list.
 */
function conformanceCopyOnLane(string $seam, string $id, string $php, ?Closure $change = null): string
{
    $file = seamConformance($seam);
    $recorded = conformancePhpRecord($seam);
    $variants = conformanceVariantsKeptOnLane($seam, $id);
    $file['variants'] = array_map(fn (array $variant): array => $variant['id'] === $recorded['id']
        ? [...$variant, 'id' => $id, 'revision' => [...$variant['revision'], 'php' => $php]] : $variant, $variants);
    $file['variants'] = $change === null ? $file['variants'] : $change($file['variants']);
    $path = sys_get_temp_dir().'/molly-conformance-'.bin2hex(random_bytes(6)).'.json';
    file_put_contents($path, json_encode($file, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES));

    return $path;
}

/** Run the conformance helper in one update mode and return what it threw, restoring the flag the run started with. */
function conformanceUpdate(string $mode, string $seam, array $record, string $path): ?Throwable
{
    $previous = getenv(SEAM_CONFORMANCE_UPDATE_FLAG);
    putenv(SEAM_CONFORMANCE_UPDATE_FLAG.'='.$mode);
    try {
        assertSeamConformanceRecord($seam, $record, $path);

        return null;
    } catch (Throwable $exception) {
        return $exception;
    } finally {
        putenv($previous === false ? SEAM_CONFORMANCE_UPDATE_FLAG : SEAM_CONFORMANCE_UPDATE_FLAG.'='.$previous);
    }
}

/** The PHP record this run would produce, built from the checked-in one. */
function conformanceRecordOnThisLane(string $seam): array
{
    $record = conformancePhpRecord($seam);

    return [...$record, 'id' => seamConformancePhpVariant(), 'revision' => [...$record['revision'], 'php' => seamConformancePhpMinor()]];
}

it('fails an update run after rewriting the PHP record, so a rewrite never counts as a pass', function () {
    $path = conformanceCopyOnLane('commands', seamConformancePhpVariant(), seamConformancePhpMinor());
    $before = array_column(json_decode(file_get_contents($path), true)['variants'], 'id');
    $record = [...conformanceRecordOnThisLane('commands'), 'limitation' => 'Rewritten by the update-mode test.'];
    $thrown = conformanceUpdate('1', 'commands', $record, $path);
    $written = json_decode(file_get_contents($path), true)['variants'];
    unlink($path);

    // A plain failure: PHPUnit's incomplete and skipped results extend AssertionFailedError and would let the run exit 0.
    expect($thrown === null ? null : get_class($thrown))->toBe(AssertionFailedError::class)
        ->and($thrown?->getMessage())->toContain('run tests/Feature/SeamExecutionTest.php again without '.SEAM_CONFORMANCE_UPDATE_FLAG)
        ->and($written[0])->toBe($record)
        ->and(array_column($written, 'id'))->toBe($before);
    // Without the flag the same helper only reads, and the edited limitation no longer matches the bundled file on any lane.
    $previous = getenv(SEAM_CONFORMANCE_UPDATE_FLAG);
    putenv(SEAM_CONFORMANCE_UPDATE_FLAG);
    try {
        expect(fn () => assertSeamConformanceRecord('commands', $record))->toThrow(AssertionFailedError::class, 'no longer match');
    } finally {
        putenv($previous === false ? SEAM_CONFORMANCE_UPDATE_FLAG : SEAM_CONFORMANCE_UPDATE_FLAG.'='.$previous);
    }
});

it('refuses an update run off the recorded lane without writing, and moves the lane only with move-lane', function () {
    // Laravel 11 on PHP 8.2 is never this run's lane: composer.json allows neither.
    $path = conformanceCopyOnLane('commands', 'php:laravel-11:pest', '8.2');
    $bytes = file_get_contents($path);
    $record = conformanceRecordOnThisLane('commands');
    try {
        $refused = conformanceUpdate('1', 'commands', $record, $path);
        $unchanged = file_get_contents($path);
        $moved = conformanceUpdate('move-lane', 'commands', $record, $path);
        $written = json_decode(file_get_contents($path), true)['variants'];
    } finally {
        unlink($path);
    }

    expect($refused === null ? null : get_class($refused))->toBe(AssertionFailedError::class)
        ->and($refused?->getMessage())->toStartWith('Wrote nothing')->toContain('php:laravel-11:pest on PHP 8.2')
        ->toContain(seamConformancePhpVariant().' on PHP '.seamConformancePhpMinor())->toContain(SEAM_CONFORMANCE_UPDATE_FLAG.'=move-lane')
        ->and($unchanged)->toBe($bytes)
        ->and($moved === null ? null : get_class($moved))->toBe(AssertionFailedError::class)
        ->and($moved?->getMessage())->toStartWith('Wrote the '.$record['id'].' record')
        ->and(array_values(array_filter($written, fn (array $variant): bool => $variant['language'] === 'php' && in_array($variant['status'], ['PASS', 'FAIL'], true))))
        ->toBe([$record]);
});

it('fails an update run cleanly, writing nothing, when a variant has no string id, language or status', function (Closure $change) {
    $path = conformanceCopyOnLane('commands', seamConformancePhpVariant(), seamConformancePhpMinor(), $change);
    $bytes = file_get_contents($path);
    // The copy holds every bundled variant the helper keeps for this lane, plus the malformed one, so the refusal is about that entry alone.
    expect(json_decode($bytes, true)['variants'])->toHaveCount(count(conformanceVariantsKeptOnLane('commands', seamConformancePhpVariant())) + 1);
    try {
        $thrown = conformanceUpdate('1', 'commands', conformanceRecordOnThisLane('commands'), $path);
        $after = file_get_contents($path);
    } finally {
        unlink($path);
    }

    expect($thrown === null ? null : get_class($thrown))->toBe(AssertionFailedError::class)
        ->and($thrown?->getMessage())->toStartWith('Wrote nothing')->toContain('string id, language and status')
        ->and($after)->toBe($bytes);
})->with([
    'a string entry' => [fn (array $variants): array => [...$variants, 'x']],
    'an entry without language or status' => [fn (array $variants): array => [...$variants, ['id' => 'go:extra']]],
]);

it('says when only package versions differ on the recorded lane', function () {
    $path = conformanceCopyOnLane('commands', seamConformancePhpVariant(), seamConformancePhpMinor());
    $recorded = conformanceRecordOnThisLane('commands');
    $installed = $recorded['revision']['packages']['laravel/framework'];
    $bumped = [...$recorded, 'revision' => [...$recorded['revision'], 'packages' => [...$recorded['revision']['packages'], 'laravel/framework' => 'v13.99.0']]];
    $previous = getenv(SEAM_CONFORMANCE_UPDATE_FLAG);
    putenv(SEAM_CONFORMANCE_UPDATE_FLAG);
    try {
        expect(fn () => assertSeamConformanceRecord('commands', $bumped, $path))->toThrow(AssertionFailedError::class,
            "Only package versions differ in the {$recorded['id']} record in resources/seams/packs/laravel-framework/commands/conformance.json: laravel/framework {$installed} -> v13.99.0. Review the lock change")
            // Any other difference keeps the general message.
            ->and(fn () => assertSeamConformanceRecord('commands', [...$bumped, 'exit_code' => 1], $path))->toThrow(AssertionFailedError::class, 'no longer matches this run');
    } finally {
        putenv($previous === false ? SEAM_CONFORMANCE_UPDATE_FLAG : SEAM_CONFORMANCE_UPDATE_FLAG.'='.$previous);
        unlink($path);
    }
});

it('marks executed evidence stale when its pack, shared contract or invariant statements change, and drifts a file that names another row', function () {
    $packs = coverageInputs()[3];
    $packs = array_map(function (array $manifest): array {
        if ($manifest['id'] === 'laravel-framework/controllers') {
            $manifest['conformance']['contract']['cases'][0]['expected']['json'] = ['ready' => 'yes'];
            // The reviewer's rewording: the assertion still exists, but the statement no longer says what it proves.
            $manifest['conformance']['invariants'][1]['statement'] = 'The response status is any 2xx code.';
        }
        if ($manifest['id'] === 'laravel-framework/commands') {
            $manifest['digest'] = str_repeat('0', 64);
        }

        return $manifest;
    }, $packs);
    $coverage = coverageProjection(packs: $packs);
    $controllers = array_values(array_filter(coverageCell($coverage, 'MME-6433/php')['evidence'], fn (array $record): bool => $record['status'] === 'PASS'))[0];

    expect(coverageFindings($coverage, 'stale_evidence'))->toBe(['laravel-framework/commands/php:laravel-13:pest pack_changed',
        'laravel-framework/controllers/php:laravel-13:pest contract_changed', 'laravel-framework/controllers/php:laravel-13:pest invariants_changed'])
        ->and($controllers['stale'])->toBeTrue()
        // A blocked record ran nothing, so neither change makes it stale.
        ->and(array_column(coverageCell($coverage, 'MME-6433/rust')['evidence'], 'stale'))->toBe([false, false]);

    $packs = array_map(fn (array $manifest): array => $manifest['id'] === 'laravel-framework/commands'
        ? [...$manifest, 'conformance' => [...$manifest['conformance'], 'source_guide_id' => 'MME-6433']] : $manifest, coverageInputs()[3]);
    $coverage = coverageProjection(packs: $packs);
    expect(coverageFindings($coverage, 'drift'))->toBe(['laravel-framework/commands conformance_row_mismatch'])
        ->and(coverageCell($coverage, 'MME-6444/php')['evidence'])->toBe([])
        ->and(cellEvidence($coverage, 'MME-6433/php'))->toBe(['php:laravel-12:pest NOT_RUN', 'php:laravel-13:pest PASS']);
});

it('derives PHP cells from the catalogue and its packs, except where the catalogue itself names an evidence gap', function () {
    $coverage = coverageProjection();
    $controllers = array_values(array_filter(app(InstructionPacks::class)->catalogue()['seams'], fn (array $row): bool => $row['source_guide_id'] === 'MME-6433'))[0];

    // The pinned upstream tests for Mix and Sail are JavaScript and shell, so the catalogue does not establish a PHP disposition.
    foreach (['MME-6574' => 'MME-7042', 'MME-6575' => 'MME-7045'] as $seam => $parent) {
        expect(coverageCell($coverage, $seam.'/php'))->toMatchArray(['disposition' => 'unknown', 'source' => 'catalogue', 'variant' => null,
            'next_action' => 'adjudicate', 'tracked_by' => $parent]);
    }
    // Only the catalogue's prose says the pinned SuperNative accessibility test is not executable, so a stored adjudication records it.
    expect(coverageCell($coverage, 'MME-6540/php'))->toMatchArray(['disposition' => 'unknown', 'source' => 'adjudication', 'owner' => 'MME-6940',
        'evidence_gap' => 'Catalogue fixtures text for MME-6540: "Evidence gap: inspected demo AccessibilityTest.php contains imports/comments/helper only, no executable test at pinned commit."',
        'next_action' => 'adjudicate', 'tracked_by' => 'MME-6940'])
        ->and(coverageCell($coverage, 'MME-6421/php'))->toMatchArray(['disposition' => 'native', 'owner' => 'MME-6583', 'decided_in' => 'MME-6421', 'source' => 'catalogue'])
        ->and(coverageCell($coverage, 'MME-6421/php')['variant'])->toMatchArray(['framework' => 'laravel/framework', 'runtime' => 'php',
            'version' => 'aad74d9d01406901dbb6e359092cf5e261b62b09', 'platforms' => ['any'], 'pack' => null])
        // An executable PHP cell names its pack and the package constraint; the pinned upstream test stays its reference.
        ->and(coverageCell($coverage, 'MME-6433/php')['variant'])->toMatchArray(['version' => '^12.0 || ^13.0', 'pack' => 'laravel-framework/controllers'])
        ->and(coverageCell($coverage, 'MME-6433/php')['upstream_reference'])->toBe($controllers['upstream_test'])
        ->and(coverageCell($coverage, 'MME-6518/php')['variant']['platforms'])->toBe(['android', 'ios'])
        ->and(coverageCell($coverage, 'MME-6530/php')['variant']['platforms'])->toBe(['linux', 'macos', 'windows']);
});

it('keeps mapped, implemented and verified as separate states with the next action each one needs', function () {
    $coverage = coverageProjection();

    expect(coverageCell($coverage, 'MME-6433/php'))->toMatchArray(['mapping' => 'mapped', 'implementation' => 'executable',
        'verification' => 'covered_by_local_fixture_tests', 'next_action' => null, 'tracked_by' => null])
        ->and(coverageCell($coverage, 'MME-6421/php'))->toMatchArray(['mapping' => 'mapped', 'implementation' => 'pending_adapter',
            'verification' => 'NOT_RUN', 'next_action' => 'implement', 'tracked_by' => 'MME-6584'])
        ->and(coverageCell($coverage, 'MME-6433/java'))->toMatchArray(['mapping' => 'candidate', 'implementation' => 'not_implemented',
            'verification' => 'NOT_RUN', 'next_action' => 'adjudicate']);
});

it('maps families many-to-many to seams and variants', function () {
    $coverage = coverageProjection();
    $families = array_column($coverage['families'], null, 'id');
    $pinned = 'php:laravel/framework:php:aad74d9d01406901dbb6e359092cf5e261b62b09:any';
    $pinnedCells = array_filter($coverage['cells'], fn (array $cell): bool => ($cell['variant']['id'] ?? null) === $pinned);

    expect(array_keys($families))->toBe(['async-queues-workflows', 'di-domain-actions', 'io-cache-config', 'persistence-transactions',
        'routing-validation-auth', 'tooling-operations-providers', 'ui-native-admin'])
        ->and(array_sum(array_column($coverage['families'], 'primary')))->toBe(155)
        // Notifications belong to two families, and one pinned Laravel variant serves every family.
        ->and($families['async-queues-workflows']['seams'])->toContain('MME-6440')
        ->and($families['io-cache-config']['seams'])->toContain('MME-6440')
        ->and($pinnedCells)->toHaveCount(66)
        ->and(array_values(array_unique(array_merge(...array_column($pinnedCells, 'families')))))->toEqualCanonicalizing(array_keys($families))
        ->and($families['routing-validation-auth']['variants'])->toContain('rust:axum:unspecified:unpinned:any', 'go:net/http:unspecified:unpinned:any',
            'php:laravel/framework:php:^12.0 || ^13.0:any', $pinned);
});

it('queues every open cell once by primary family and language and counts the issues that already track it', function () {
    $coverage = coverageProjection();
    $queued = array_merge(...array_column($coverage['queues'], 'cells'));
    $tickets = array_column($coverage['seams'], 'tickets', 'id');
    $open = array_column(array_filter($coverage['cells'], fn (array $cell): bool => $cell['next_action'] !== null), 'id');
    $issues = [];
    foreach ($coverage['queues'] as $queue) {
        foreach ($queue['issues'] as $issue => $count) {
            $issues[$queue['language'] === 'php' ? 'php' : $issue] = ($issues[$queue['language'] === 'php' ? 'php' : $issue] ?? 0) + $count;
        }
    }

    expect($coverage['queues'])->toHaveCount(28)
        ->and($queued)->toEqualCanonicalizing($open)
        ->and($queued)->toHaveCount(618)
        ->and(array_column(array_filter($coverage['cells'], fn (array $cell): bool => $cell['next_action'] === null), 'id'))->toBe(['MME-6433/php', 'MME-6444/php'])
        ->and($issues)->toEqualCanonicalizing(['php' => 153, 'MME-9411' => 459, 'MME-9410' => 6]);
    foreach ($coverage['queues'] as $queue) {
        expect($queue['id'])->toBe($queue['family'].'/'.$queue['language'])
            ->and(array_sum($queue['actions']))->toBe(count($queue['cells']))
            ->and(array_sum($queue['issues']))->toBe(count($queue['cells']));
        foreach ($queue['cells'] as $id) {
            $cell = coverageCell($coverage, $id);
            expect($cell['families'][0])->toBe($queue['family']);
            if ($cell['language'] === 'php') {
                // Existing Laravel issues already track every PHP cell, so the queue names them instead of proposing new ones.
                expect(array_values($tickets[$cell['source_guide_id']]))->toContain($cell['tracked_by']);
            }
        }
    }
});

it('reports a catalogue row or package without an adjudication as an omission', function () {
    [$catalogue, $file] = coverageInputs();
    $file['seams'] = array_values(array_filter($file['seams'], fn (array $seam): bool => $seam['id'] !== 'MME-6421'));
    $file['platforms'] = array_values(array_filter($file['platforms'], fn (array $entry): bool => $entry['id'] !== 'laravel/valet'));
    $coverage = coverageProjection(coverage: $file);

    expect($coverage['status'])->toBe('fail')
        ->and(coverageFindings($coverage, 'omissions'))->toBe(['MME-6421 not_adjudicated', 'laravel/valet no_platform'])
        ->and($coverage['counts']['cells'])->toBe(620)
        ->and(coverageCell($coverage, 'MME-6421/php')['families'])->toBe([])
        ->and(coverageCell($coverage, 'MME-6569/php')['variant']['platforms'])->toBe([])
        ->and(array_column($coverage['queues'], 'id'))->toContain('unclassified/php');

    $catalogue['seams'][] = [...$catalogue['seams'][0], 'source_guide_id' => 'MME-99999', 'name' => 'Unreviewed seam'];
    $coverage = coverageProjection($catalogue);
    expect(coverageFindings($coverage, 'omissions'))->toBe(['MME-99999 not_adjudicated'])
        ->and(coverageFindings($coverage, 'drift'))->toBe(['catalogue catalogue_sha256_changed'])
        ->and($coverage['counts']['cells'])->toBe(624);
});

it('reports repeated catalogue, seam, cell, family and package IDs', function () {
    [$catalogue, $file] = coverageInputs();
    $catalogue['seams'][] = $catalogue['seams'][0];
    foreach (['seams', 'cells', 'families', 'platforms'] as $list) {
        $file[$list][] = $file[$list][0];
    }
    $file = coverageWithEntry($file, 'seams', 'MME-6422', fn (array $seam): array => [...$seam, 'families' => [...$seam['families'], ...$seam['families']]]);
    $coverage = coverageProjection($catalogue, $file);

    expect(coverageFindings($coverage, 'duplicate_ids'))->toBe(['MME-6421 catalogue_duplicate', 'MME-6421 seam_duplicate',
        'MME-6422 family_repeated', $file['cells'][0]['id'].' cell_duplicate', 'filament/actions package_duplicate', 'routing-validation-auth family_duplicate'])
        ->and($coverage['counts']['cells'])->toBe(620);
});

it('reports renamed or removed IDs, unused families and a changed catalogue file as drift', function () {
    [$catalogue, $file] = coverageInputs();
    $coverage = coverageProjection(catalogueWithRow($catalogue, 'MME-6421', fn (array $row): array => [...$row, 'source_guide_id' => 'MME-6421A']));

    expect(coverageFindings($coverage, 'drift'))->toBe(['MME-6421 removed_or_renamed', 'catalogue catalogue_sha256_changed'])
        ->and(coverageFindings($coverage, 'omissions'))->toBe(['MME-6421A not_adjudicated']);

    $coverage = coverageProjection(catalogueWithRow($catalogue, 'MME-6444', null));
    expect(coverageFindings($coverage, 'drift'))->toBe(['MME-6444 removed_or_renamed', 'MME-6444/go removed_or_renamed',
        'MME-6444/java removed_or_renamed', 'MME-6444/rust removed_or_renamed', 'catalogue catalogue_sha256_changed', 'laravel-framework/commands removed_or_renamed'])
        ->and($coverage['counts']['cells'])->toBe(616);

    $file['families'][] = ['id' => 'orphan', 'name' => 'Orphan'];
    $file['platforms'][] = ['id' => 'acme/retired', 'platforms' => ['any']];
    $coverage = coverageProjection(coverage: $file, blob: str_repeat('0', 40));
    expect(coverageFindings($coverage, 'drift'))->toBe(['acme/retired removed_or_renamed', 'catalogue catalogue_blob_changed', 'orphan family_unused']);
});

it('refuses a bundled pack that names a catalogue row of another package', function () {
    [$catalogue, $file, $blob, $packs] = coverageInputs();
    // Point the laravel/framework commands pack at MME-6569, a laravel/valet row.
    $packs = array_map(fn (array $pack): array => $pack['id'] === 'laravel-framework/commands' ? [...$pack, 'source_guide_id' => 'MME-6569'] : $pack, $packs);
    $coverage = SeamCoverage::project($catalogue, $file, $blob, $packs);

    expect(coverageFindings($coverage, 'drift'))->toBe(['laravel-framework/commands pack_package_mismatch'])
        ->and($coverage['checks']['drift']['findings'][0])->toMatchArray(['expected' => 'laravel/valet', 'observed' => 'laravel/framework'])
        ->and(coverageCell($coverage, 'MME-6569/php')['variant']['pack'])->toBeNull()
        ->and(coverageCell($coverage, 'MME-6444/php')['variant']['pack'])->toBeNull()
        ->and(array_column(SeamCoverage::view($coverage, 'MME-6569')['seams'], 'packs'))->toBe([[]]);
});

it('refuses unsupported platforms, languages, dispositions and owners', function () {
    $file = coverageInputs()[1];
    $file = coverageWithEntry($file, 'platforms', 'nativephp/desktop', fn (array $entry): array => [...$entry, 'platforms' => ['macOS']]);
    $file = coverageWithEntry($file, 'platforms', 'laravel/framework', fn (array $entry): array => [...$entry, 'platforms' => ['any', 'ios']]);
    $file = coverageWithEntry($file, 'cells', 'MME-6433/rust', fn (array $cell): array => [...$cell, 'variant' => [...$cell['variant'], 'platforms' => ['wasm']]]);
    $file = coverageWithEntry($file, 'cells', 'MME-6433/go', fn (array $cell): array => [...$cell, 'disposition' => 'equivalent', 'owner' => 'Mary']);
    $file = coverageWithEntry($file, 'cells', 'MME-6433/java', fn (array $cell): array => [...$cell, 'id' => 'MME-6433/kotlin']);
    $file['default_owner'] = 'unassigned';
    $coverage = coverageProjection(coverage: $file);

    expect(coverageFindings($coverage, 'unsupported_values'))->toBe(['MME-6433/go disposition_unsupported', 'MME-6433/go owner_invalid',
        'MME-6433/kotlin language_unsupported', 'MME-6433/rust platform_unsupported', 'default_owner owner_invalid',
        'laravel/framework platform_contradictory', 'nativephp/desktop platform_unsupported'])
        // A refused adjudication is not used; its cell shows what a missing adjudication shows.
        ->and(coverageCell($coverage, 'MME-6433/rust'))->toMatchArray(['source' => 'none', 'disposition' => 'unknown', 'owner' => null, 'tracked_by' => null])
        ->and(coverageCell($coverage, 'MME-6530/php')['variant']['platforms'])->toBe([])
        ->and(array_column($coverage['queues'], 'issues', 'id')['routing-validation-auth/rust'])->toHaveKey('untracked');
});

it('refuses an equivalence claim without a reference, a variant, or a version and native capability or gap', function () {
    $file = coverageInputs()[1];
    $file = coverageWithEntry($file, 'cells', 'MME-6444/go', fn (array $cell): array => [...$cell, 'disposition' => 'native']);
    $file = coverageWithEntry($file, 'cells', 'MME-6433/rust', fn (array $cell): array => [...$cell, 'disposition' => 'native', 'evidence_gap' => null]);
    $file = coverageWithEntry($file, 'cells', 'MME-6433/go', fn (array $cell): array => [...$cell, 'disposition' => 'native',
        'variant' => [...$cell['variant'], 'version' => '1.27'], 'evidence_gap' => null]);
    $coverage = coverageProjection(coverage: $file);

    expect(coverageFindings($coverage, 'unsupported_values'))->toBe(['MME-6433/rust gap_required', 'MME-6444/go reference_required', 'MME-6444/go variant_required'])
        // A pinned version, a native capability and a reference need no gap, so this claim is accepted.
        ->and(coverageCell($coverage, 'MME-6433/go'))->toMatchArray(['disposition' => 'native', 'mapping' => 'mapped', 'next_action' => 'implement'])
        ->and(coverageCell($coverage, 'MME-6433/rust'))->toMatchArray(['disposition' => 'unknown', 'source' => 'none'])
        ->and(coverageCell($coverage, 'MME-6444/go'))->toMatchArray(['disposition' => 'unknown', 'source' => 'none']);
});

it('closes a cell adjudicated as having no equivalent only under an issue owner', function () {
    $file = coverageWithEntry(coverageInputs()[1], 'cells', 'MME-6444/java', fn (array $cell): array => [...$cell, 'disposition' => 'no_equivalent']);
    $coverage = coverageProjection(coverage: $file);

    expect(coverageCell($coverage, 'MME-6444/java'))->toMatchArray(['disposition' => 'no_equivalent', 'mapping' => 'mapped', 'owner' => 'MME-9410', 'next_action' => null])
        ->and(array_merge(...array_column($coverage['queues'], 'cells')))->not->toContain('MME-6444/java');

    $coverage = coverageProjection(coverage: coverageWithEntry($file, 'cells', 'MME-6444/java', fn (array $cell): array => [...$cell, 'owner' => 'unassigned']));
    expect(coverageFindings($coverage, 'unsupported_values'))->toBe(['MME-6444/java owner_invalid'])
        ->and(coverageCell($coverage, 'MME-6444/java'))->toMatchArray(['disposition' => 'unknown', 'next_action' => 'adjudicate', 'tracked_by' => 'MME-9411']);
});

it('marks decisions stale when a catalogue field they depend on changes, and only then', function () {
    $catalogue = coverageInputs()[0];
    $coverage = coverageProjection(catalogueWithRow($catalogue, 'MME-6433', fn (array $row): array => [...$row, 'name' => 'HTTP Controllers']));

    expect(coverageFindings($coverage, 'stale_evidence'))->toBe(['MME-6433 row_changed', 'MME-6433/go row_changed', 'MME-6433/java row_changed', 'MME-6433/rust row_changed'])
        ->and(coverageFindings($coverage, 'drift'))->toBe(['catalogue catalogue_sha256_changed'])
        ->and(coverageCell($coverage, 'MME-6433/rust'))->toMatchArray(['stale' => true, 'next_action' => 'review'])
        ->and(coverageCell($coverage, 'MME-6433/php')['stale'])->toBeFalse();

    // Recording a PHP result changes verification_state, which no family, platform or cell decision depends on.
    $coverage = coverageProjection(catalogueWithRow($catalogue, 'MME-6421', fn (array $row): array => [...$row, 'verification_state' => 'covered_by_local_fixture_tests']));
    expect(allCoverageFindings($coverage))->toBe(['drift: catalogue catalogue_sha256_changed'])
        ->and(array_keys($coverage['counts']['verification']))->toBe(['NOT_RUN', 'covered_by_local_fixture_tests']);

    // Reordering keys inside every row changes no decision digest.
    $sorted = $catalogue;
    $sorted['seams'] = array_map(function (array $row): array {
        ksort($row);

        return $row;
    }, $catalogue['seams']);
    expect(allCoverageFindings(coverageProjection($sorted)))->toBe(['drift: catalogue catalogue_sha256_changed']);
});

it('reports malformed catalogue rows and adjudications instead of failing or using them', function () {
    [$catalogue, $file] = coverageInputs();
    unset($catalogue['seams'][0]['availability']);
    $file = coverageWithEntry($file, 'cells', 'MME-6433/rust', fn (array $cell): array => [...$cell, 'variant' => [...$cell['variant'], 'platforms' => 'any']]);
    $file = coverageWithEntry($file, 'cells', 'MME-6433/go', fn (array $cell): array => [...$cell, 'variant' => [...$cell['variant'], 'platforms' => []]]);
    $coverage = coverageProjection($catalogue, $file);

    expect(coverageFindings($coverage, 'unsupported_values'))->toBe(['MME-6421 field_missing'])
        ->and($coverage['checks']['unsupported_values']['findings'][0]['observed'])->toBe(['availability'])
        ->and(coverageFindings($coverage, 'omissions'))->toBe(['MME-6433/go no_platform', 'MME-6433/rust no_platform'])
        // The refused row is reported once, not again as a removed ID under drift.
        ->and(coverageFindings($coverage, 'drift'))->toBe(['catalogue catalogue_sha256_changed'])
        ->and($coverage['counts']['cells'])->toBe(616)
        ->and(coverageCell($coverage, 'MME-6433/rust')['source'])->toBe('none')
        ->and(coverageCell($coverage, 'MME-6433/go')['source'])->toBe('none');
});

it('stops on a catalogue or coverage schema it cannot read', function (string $file) {
    [$catalogue, $coverage] = coverageInputs();
    if ($file === 'catalogue') {
        $catalogue['schema_version'] = 2;
    } else {
        $coverage['schema_version'] = 2;
    }

    expect(fn () => coverageProjection($catalogue, $coverage))->toThrow(SeamError::class, 'COVERAGE_SCHEMA_UNSUPPORTED');
})->with(['catalogue', 'coverage']);

it('projects the same cells and queues whatever order the inputs list them in', function () {
    [$catalogue, $file, $blob, $packs] = coverageInputs();
    $first = SeamCoverage::project($catalogue, $file, $blob, $packs);
    $catalogue['seams'] = array_reverse($catalogue['seams']);
    foreach (['seams', 'cells', 'families', 'platforms'] as $list) {
        $file[$list] = array_reverse($file[$list]);
    }
    $reordered = SeamCoverage::project($catalogue, $file, $blob, array_reverse($packs));

    expect(coverageProjection()['digest'])->toBe($first['digest']);
    foreach (['counts', 'families', 'queues', 'seams', 'cells'] as $key) {
        expect($reordered[$key])->toBe($first[$key], $key);
    }
});

it('returns cells only for a seam or family filter, with one digest for every view', function () {
    $full = coverageProjection();
    $seam = SeamCoverage::view($full, 'MME-6433');
    $family = SeamCoverage::view($full, family: 'di-domain-actions');
    $both = SeamCoverage::view($full, 'MME-6460', 'tooling-operations-providers');

    expect(SeamCoverage::view($full))->not->toHaveKeys(['cells', 'seams', 'filter'])
        ->and(array_column($seam['cells'], 'id'))->toBe(['MME-6433/php', 'MME-6433/rust', 'MME-6433/go', 'MME-6433/java'])
        ->and(array_column($seam['seams'], 'id'))->toBe(['MME-6433'])
        ->and($family['cells'])->toHaveCount(4 * count(array_column($full['families'], 'seams', 'id')['di-domain-actions']))
        ->and(array_column($both['seams'], 'id'))->toBe(['MME-6460'])
        ->and(array_unique([$seam['digest'], $family['digest'], $both['digest'], SeamCoverage::view($full)['digest']]))->toBe([$full['digest']])
        ->and(fn () => SeamCoverage::view($full, 'MME-1'))->toThrow(SeamError::class, 'INPUT_INVALID')
        ->and(fn () => SeamCoverage::view($full, family: 'admin'))->toThrow(SeamError::class, 'INPUT_INVALID');
});

it('returns the same coverage from Artisan and the read-only MCP tool for the same arguments, and summarizes it without --json', function (array $arguments) {
    $expected = app(SeamWorkflow::class)->handle(['operation' => 'coverage', ...$arguments]);
    $options = [];
    foreach ($arguments as $name => $value) {
        $options['--'.$name] = $value;
    }

    expect(Artisan::call('molly:seam', ['operation' => 'coverage', ...$options, '--json' => true]))->toBe(0)
        ->and(json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR))->toBe($expected);
    $structured = null;
    MollyServer::tool(MollySeamRead::class, ['operation' => 'coverage', ...$arguments])->assertOk()
        ->assertStructuredContent(function ($json) use (&$structured) {
            $structured = $json->toArray();

            return $json->etc();
        });
    expect($structured)->toBe($expected);

    expect(Artisan::call('molly:seam', ['operation' => 'coverage', ...$options]))->toBe(0);
    $output = Artisan::output();
    expect($output)->toContain('620 cells from 155 catalogue rows')
        ->and($output)->toContain('All 5 coverage checks pass')
        ->and($output)->toContain('routing-validation-auth/rust');
    if ($arguments !== []) {
        expect($output)->toContain('MME-6433/rust');
    }
})->with([
    'default view' => [[]],
    'one seam' => [['seam' => 'MME-6433']],
    'one family' => [['family' => 'routing-validation-auth']],
]);

it('says when no catalogue row matches both a seam and a family filter', function () {
    $arguments = ['operation' => 'coverage', '--seam' => 'MME-6433', '--family' => 'ui-native-admin'];

    expect(Artisan::call('molly:seam', [...$arguments, '--json' => true]))->toBe(0)
        ->and(json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR))->toMatchArray([
            'filter' => ['seam' => 'MME-6433', 'family' => 'ui-native-admin'], 'seams' => [], 'cells' => []])
        ->and(Artisan::call('molly:seam', $arguments))->toBe(0)
        ->and(Artisan::output())->toContain('No catalogue row matches both --seam=MME-6433 and --family=ui-native-admin.');
});
