<?php

use Illuminate\Support\Facades\Artisan;
use Sifrious\Molly\Actions\SeamWorkflow;
use Sifrious\Molly\Mcp\MollySeamRead;
use Sifrious\Molly\Mcp\MollyServer;
use Sifrious\Molly\Seams\InstructionPacks;
use Sifrious\Molly\Seams\SeamCoverage;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraphRecords;

/** @return array{0: array, 1: array} The bundled catalogue and coverage file. */
function coverageInputs(): array
{
    $packs = app(InstructionPacks::class);

    return [$packs->catalogue(), $packs->coverage()];
}

/** @return list<string> Each finding of one check as "id reason". */
function coverageFindings(array $coverage, string $check): array
{
    return array_map(fn (array $finding): string => $finding['id'].' '.$finding['reason'], $coverage['checks'][$check]['findings']);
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

it('projects one cell per catalogue row and language, and every catalogue check passes', function () {
    [$catalogue] = coverageInputs();
    $coverage = app(SeamWorkflow::class)->handle(['operation' => 'coverage']);

    foreach (SeamCoverage::CHECKS as $check) {
        expect($coverage['checks'][$check])->toBe(['status' => 'pass', 'findings' => []], $check);
    }
    expect($coverage['status'])->toBe('pass')
        ->and($coverage['counts'])->toMatchArray(['rows' => 155, 'core' => 68, 'ecosystem' => 87, 'languages' => 4, 'cells' => 620])
        ->and($coverage['counts']['disposition'])->toBe(['native' => 153, 'composed' => 0, 'partial' => 0, 'no_equivalent' => 0, 'not_applicable' => 0, 'unknown' => 467])
        ->and($coverage['counts']['mapping'])->toBe(['mapped' => 153, 'candidate' => 4, 'unmapped' => 463])
        ->and($coverage['counts']['implementation'])->toBe(['executable' => 2, 'pending_adapter' => 153, 'not_implemented' => 465])
        ->and($coverage['counts']['verification'])->toBe(['NOT_RUN' => 618, 'covered_by_local_fixture_tests' => 2])
        // The frozen digest is the seam graph's catalogue source digest, so both projections bind to one catalogue.
        ->and($coverage['catalogue']['sha256'])->toBe(SeamGraphRecords::digest($catalogue))
        ->and($coverage['catalogue']['frozen'])->toBe(['commit' => '862906712fdc0663ce14d2b58fa8ddc2129d0b5f',
            'blob' => '42b0c0fbe370c629e3ace7f689ed1db51b0230aa', 'sha256' => $coverage['catalogue']['sha256']]);
    foreach (array_keys(SeamCoverage::LANGUAGES) as $language) {
        expect(array_sum($coverage['counts']['by_language'][$language]['disposition']))->toBe(155, $language);
    }
});

it('keeps every catalogue ID, guide link, upstream test and ticket', function () {
    [$catalogue] = coverageInputs();
    $coverage = SeamCoverage::project(...coverageInputs());
    $seams = array_column($coverage['seams'], null, 'id');

    expect($seams)->toHaveCount(155);
    foreach ($catalogue['seams'] as $row) {
        $seam = $seams[$row['source_guide_id']];
        expect($seam['name'])->toBe($row['name'])
            ->and($seam['guide_url'])->toBe($row['guide_url'])
            ->and($seam['upstream_test'])->toBe($row['upstream_test'])
            ->and($seam['tickets'])->toBe(['parent' => $row['parent'], 'generator' => $row['generator'], 'verification' => $row['verification']])
            ->and($seam['core'])->toBe(in_array('package:laravel/framework', $row['labels'], true))
            ->and($seam['families'])->not->toBe([]);
    }
});

it('gives every cell an owner, rationale, version or gap, reference or gap, native capability or gap and a family', function () {
    $coverage = SeamCoverage::project(...coverageInputs());

    foreach ($coverage['cells'] as $cell) {
        expect(array_keys($cell))->toBe(['id', 'source_guide_id', 'language', 'families', 'disposition', 'mapping', 'implementation', 'verification',
            'owner', 'rationale', 'variant', 'native_capability', 'upstream_reference', 'evidence_gap', 'decided_in', 'source', 'recorded_against',
            'stale', 'next_action', 'tracked_by'])
            ->and($cell['owner'])->toMatch('/\A(unassigned|MME-[0-9]+)\z/')
            ->and(trim($cell['rationale']))->not->toBe('')
            ->and($cell['families'])->not->toBe([])
            ->and($cell['upstream_reference'] ?? $cell['evidence_gap'])->not->toBeNull($cell['id'])
            ->and($cell['variant']['version'] ?? $cell['evidence_gap'])->not->toBeNull($cell['id'])
            ->and($cell['native_capability'] ?? $cell['evidence_gap'])->not->toBeNull($cell['id']);
    }
});

it('claims no Rust, Go or Java equivalent and derives PHP only from the catalogue', function () {
    $coverage = SeamCoverage::project(...coverageInputs());
    $others = array_filter($coverage['cells'], fn (array $cell): bool => $cell['language'] !== 'php');
    $adjudicated = array_column(array_filter($others, fn (array $cell): bool => $cell['source'] === 'adjudication'), 'owner', 'id');
    ksort($adjudicated);

    expect(array_unique(array_column($others, 'disposition')))->toBe(['unknown'])
        ->and(array_unique(array_column($others, 'implementation')))->toBe(['not_implemented'])
        ->and(array_unique(array_column($others, 'verification')))->toBe(['NOT_RUN'])
        ->and($adjudicated)->toBe(array_fill_keys(['MME-6433/go', 'MME-6433/java', 'MME-6433/rust', 'MME-6444/go', 'MME-6444/java', 'MME-6444/rust'], 'MME-9410'))
        ->and(coverageCell($coverage, 'MME-6421/rust'))->toMatchArray(['disposition' => 'unknown', 'mapping' => 'unmapped', 'owner' => 'unassigned',
            'source' => 'none', 'variant' => null, 'upstream_reference' => null, 'evidence_gap' => 'No upstream Rust reference is recorded.',
            'next_action' => 'adjudicate', 'tracked_by' => null])
        ->and(coverageCell($coverage, 'MME-6433/rust'))->toMatchArray(['disposition' => 'unknown', 'mapping' => 'candidate', 'decided_in' => 'MME-9408',
            'upstream_reference' => 'https://docs.rs/axum/latest/axum/handler/index.html', 'next_action' => 'adjudicate', 'tracked_by' => 'MME-9410'])
        ->and(coverageCell($coverage, 'MME-6433/rust')['variant'])->toBe(['id' => 'rust:axum:unspecified:unpinned:any', 'language' => 'rust',
            'framework' => 'axum', 'runtime' => null, 'version' => null, 'platforms' => ['any']])
        ->and(coverageCell($coverage, 'MME-6444/go'))->toMatchArray(['mapping' => 'unmapped', 'variant' => null, 'tracked_by' => 'MME-9410']);

    // The pinned upstream tests for Mix and Sail are JavaScript and shell, so the catalogue does not establish a PHP disposition.
    foreach (['MME-6574' => 'MME-7042', 'MME-6575' => 'MME-7045'] as $seam => $parent) {
        expect(coverageCell($coverage, $seam.'/php'))->toMatchArray(['disposition' => 'unknown', 'source' => 'catalogue', 'variant' => null,
            'next_action' => 'adjudicate', 'tracked_by' => $parent]);
    }
    expect(coverageCell($coverage, 'MME-6421/php'))->toMatchArray(['disposition' => 'native', 'owner' => 'MME-6583', 'decided_in' => 'MME-6421', 'source' => 'catalogue'])
        ->and(coverageCell($coverage, 'MME-6421/php')['variant'])->toMatchArray(['framework' => 'laravel/framework', 'runtime' => 'php',
            'version' => 'aad74d9d01406901dbb6e359092cf5e261b62b09', 'platforms' => ['any']])
        ->and(coverageCell($coverage, 'MME-6518/php')['variant']['platforms'])->toBe(['android', 'ios'])
        ->and(coverageCell($coverage, 'MME-6530/php')['variant']['platforms'])->toBe(['linux', 'macos', 'windows']);
});

it('keeps mapped, implemented and verified as separate states with the next action each one needs', function () {
    $coverage = SeamCoverage::project(...coverageInputs());

    expect(coverageCell($coverage, 'MME-6433/php'))->toMatchArray(['mapping' => 'mapped', 'implementation' => 'executable',
        'verification' => 'covered_by_local_fixture_tests', 'next_action' => null, 'tracked_by' => null])
        ->and(coverageCell($coverage, 'MME-6421/php'))->toMatchArray(['mapping' => 'mapped', 'implementation' => 'pending_adapter',
            'verification' => 'NOT_RUN', 'next_action' => 'implement', 'tracked_by' => 'MME-6584'])
        ->and(coverageCell($coverage, 'MME-6433/java'))->toMatchArray(['mapping' => 'candidate', 'implementation' => 'not_implemented',
            'verification' => 'NOT_RUN', 'next_action' => 'adjudicate']);
});

it('maps families many-to-many to seams and variants', function () {
    $coverage = SeamCoverage::project(...coverageInputs());
    $families = array_column($coverage['families'], null, 'id');
    $variants = array_column($coverage['variants'], null, 'id');
    $framework = 'php:laravel/framework:php:aad74d9d01406901dbb6e359092cf5e261b62b09:any';

    expect(array_keys($families))->toBe(['async-queues-workflows', 'di-domain-actions', 'io-cache-config', 'persistence-transactions',
        'routing-validation-auth', 'tooling-operations-providers', 'ui-native-admin'])
        ->and(array_sum(array_column($coverage['families'], 'primary')))->toBe(155)
        // Notifications belong to two families, and one Laravel variant serves every family.
        ->and($families['async-queues-workflows']['seams'])->toContain('MME-6440')
        ->and($families['io-cache-config']['seams'])->toContain('MME-6440')
        ->and($variants[$framework]['families'])->toBe(array_keys($families))
        ->and($variants[$framework]['cells'])->toHaveCount(68)
        ->and($families['routing-validation-auth']['variants'])->toContain('rust:axum:unspecified:unpinned:any', 'go:net/http:unspecified:unpinned:any', $framework);
});

it('queues each open cell once by primary family and language and names the issue that already tracks it', function () {
    $coverage = SeamCoverage::project(...coverageInputs());
    $items = array_merge(...array_column($coverage['queues'], 'items'));
    $tickets = array_column($coverage['seams'], 'tickets', 'id');
    $open = array_column(array_filter($coverage['cells'], fn (array $cell): bool => $cell['next_action'] !== null), 'id');

    expect($coverage['queues'])->toHaveCount(28)
        ->and(array_column($items, 'cell'))->toEqualCanonicalizing($open)
        ->and(array_column($items, 'cell'))->toHaveCount(618)
        ->and(array_sum(array_column($coverage['queues'], 'untracked')))->toBe(459)
        ->and(array_sum(array_column($coverage['queues'], 'tracked')))->toBe(159);
    foreach ($coverage['queues'] as $queue) {
        expect($queue['id'])->toBe($queue['family'].'/'.$queue['language'])
            ->and($queue['tracked'] + $queue['untracked'])->toBe(count($queue['items']))
            ->and(array_sum($queue['actions']))->toBe(count($queue['items']));
        foreach ($queue['items'] as $item) {
            $cell = coverageCell($coverage, $item['cell']);
            expect($cell['families'][0])->toBe($queue['family'])->and($item['also_in'])->toBe(array_slice($cell['families'], 1));
            if ($cell['language'] === 'php') {
                // Existing Laravel issues already track every PHP cell, so the queue names them instead of proposing new ones.
                expect(array_values($tickets[$cell['source_guide_id']]))->toContain($item['tracked_by']);
            }
        }
    }
});

it('reports a catalogue row without an adjudication as an omission', function () {
    [$catalogue, $file] = coverageInputs();
    $file['seams'] = array_values(array_filter($file['seams'], fn (array $seam): bool => $seam['id'] !== 'MME-6421'));
    $coverage = SeamCoverage::project($catalogue, $file);

    expect($coverage['status'])->toBe('fail')
        ->and(coverageFindings($coverage, 'omissions'))->toBe(['MME-6421 not_adjudicated'])
        ->and($coverage['counts']['cells'])->toBe(620)
        ->and(coverageCell($coverage, 'MME-6421/php')['families'])->toBe([])
        ->and(array_column($coverage['queues'], 'id'))->toContain('unclassified/php');

    $added = $catalogue;
    $added['seams'][] = [...$catalogue['seams'][0], 'source_guide_id' => 'MME-99999', 'name' => 'Unreviewed seam'];
    $coverage = SeamCoverage::project($added, coverageInputs()[1]);
    expect(coverageFindings($coverage, 'omissions'))->toBe(['MME-99999 not_adjudicated'])
        ->and(coverageFindings($coverage, 'drift'))->toBe(['catalogue catalogue_changed'])
        ->and($coverage['counts']['cells'])->toBe(624);
});

it('reports repeated catalogue, seam, cell and family IDs', function () {
    [$catalogue, $file] = coverageInputs();
    $catalogue['seams'][] = $catalogue['seams'][0];
    $file['seams'][] = $file['seams'][0];
    $file['cells'][] = $file['cells'][0];
    $file = coverageWithEntry($file, 'seams', 'MME-6422', fn (array $seam): array => [...$seam, 'families' => [...$seam['families'], ...$seam['families']]]);
    $coverage = SeamCoverage::project($catalogue, $file);

    expect(coverageFindings($coverage, 'duplicate_ids'))->toBe(['MME-6421 catalogue_duplicate', 'MME-6421 seam_duplicate',
        'MME-6422 family_repeated', $file['cells'][0]['id'].' cell_duplicate'])
        ->and($coverage['counts']['cells'])->toBe(620);
});

it('reports a renamed or removed catalogue ID as drift', function () {
    [$catalogue, $file] = coverageInputs();
    $coverage = SeamCoverage::project(catalogueWithRow($catalogue, 'MME-6421', fn (array $row): array => [...$row, 'source_guide_id' => 'MME-6421A']), $file);

    expect(coverageFindings($coverage, 'drift'))->toBe(['MME-6421 removed_or_renamed', 'catalogue catalogue_changed'])
        ->and(coverageFindings($coverage, 'omissions'))->toBe(['MME-6421A not_adjudicated']);

    $coverage = SeamCoverage::project(catalogueWithRow($catalogue, 'MME-6444', null), $file);
    expect(coverageFindings($coverage, 'drift'))->toBe(['MME-6444 removed_or_renamed', 'MME-6444/go removed_or_renamed',
        'MME-6444/java removed_or_renamed', 'MME-6444/rust removed_or_renamed', 'catalogue catalogue_changed'])
        ->and($coverage['counts']['cells'])->toBe(616);
});

it('refuses unsupported platforms, languages, dispositions and owners', function () {
    [$catalogue, $file] = coverageInputs();
    $file = coverageWithEntry($file, 'seams', 'MME-6530', fn (array $seam): array => [...$seam, 'platforms' => ['macOS']]);
    $file = coverageWithEntry($file, 'cells', 'MME-6433/rust', fn (array $cell): array => [...$cell, 'variant' => [...$cell['variant'], 'platforms' => ['wasm']]]);
    $file = coverageWithEntry($file, 'cells', 'MME-6433/go', fn (array $cell): array => [...$cell, 'disposition' => 'equivalent', 'owner' => 'Mary']);
    $file = coverageWithEntry($file, 'cells', 'MME-6433/java', fn (array $cell): array => [...$cell, 'id' => 'MME-6433/kotlin']);
    $coverage = SeamCoverage::project($catalogue, $file);

    expect(coverageFindings($coverage, 'unsupported_values'))->toBe(['MME-6433/go disposition_unsupported', 'MME-6433/go owner_invalid',
        'MME-6433/kotlin language_unsupported', 'MME-6433/rust platform_unsupported', 'MME-6530 platform_unsupported'])
        // A refused adjudication is not used; its cell keeps the unknown disposition a missing adjudication has.
        ->and(coverageCell($coverage, 'MME-6433/rust'))->toMatchArray(['source' => 'none', 'disposition' => 'unknown', 'owner' => 'unassigned'])
        ->and(coverageCell($coverage, 'MME-6530/php')['variant']['platforms'])->toBe([]);
});

it('refuses an equivalence claim without an upstream reference', function () {
    [$catalogue, $file] = coverageInputs();
    $file = coverageWithEntry($file, 'cells', 'MME-6444/go', fn (array $cell): array => [...$cell, 'disposition' => 'native']);
    $coverage = SeamCoverage::project($catalogue, $file);

    expect(coverageFindings($coverage, 'unsupported_values'))->toBe(['MME-6444/go reference_required'])
        ->and(coverageCell($coverage, 'MME-6444/go'))->toMatchArray(['disposition' => 'unknown', 'source' => 'none']);
});

it('marks evidence stale when its catalogue row changes after it was recorded', function () {
    [$catalogue, $file] = coverageInputs();
    $coverage = SeamCoverage::project(catalogueWithRow($catalogue, 'MME-6433', fn (array $row): array => [...$row, 'name' => 'HTTP controllers']), $file);

    expect(coverageFindings($coverage, 'stale_evidence'))->toBe(['MME-6433 row_changed', 'MME-6433/go row_changed', 'MME-6433/java row_changed', 'MME-6433/rust row_changed'])
        ->and(coverageFindings($coverage, 'drift'))->toBe(['catalogue catalogue_changed'])
        ->and(coverageCell($coverage, 'MME-6433/rust'))->toMatchArray(['stale' => true, 'next_action' => 'review'])
        ->and(coverageCell($coverage, 'MME-6433/php')['stale'])->toBeFalse();
});

it('stops on a catalogue or coverage schema it cannot read', function (string $file) {
    [$catalogue, $coverage] = coverageInputs();
    if ($file === 'catalogue') {
        $catalogue['schema_version'] = 2;
    } else {
        $coverage['schema_version'] = 2;
    }

    expect(fn () => SeamCoverage::project($catalogue, $coverage))->toThrow(SeamError::class, 'COVERAGE_SCHEMA_UNSUPPORTED');
})->with(['catalogue', 'coverage']);

it('projects the same cells and queues whatever order the inputs list them in', function () {
    [$catalogue, $file] = coverageInputs();
    $first = SeamCoverage::project($catalogue, $file);
    $catalogue['seams'] = array_reverse($catalogue['seams']);
    $file['seams'] = array_reverse($file['seams']);
    $file['cells'] = array_reverse($file['cells']);
    $file['families'] = array_reverse($file['families']);
    $reordered = SeamCoverage::project($catalogue, $file);

    expect(SeamCoverage::project(...coverageInputs())['digest'])->toBe($first['digest']);
    foreach (['counts', 'families', 'variants', 'seams', 'cells', 'queues'] as $key) {
        expect($reordered[$key])->toBe($first[$key], $key);
    }
});

it('returns the same coverage from Artisan and the read-only MCP tool, and summarizes it without --json', function () {
    $expected = app(SeamWorkflow::class)->handle(['operation' => 'coverage']);

    expect(Artisan::call('molly:seam', ['operation' => 'coverage', '--json' => true]))->toBe(0)
        ->and(json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR))->toBe($expected);
    $structured = null;
    MollyServer::tool(MollySeamRead::class, ['operation' => 'coverage'])->assertOk()
        ->assertStructuredContent(function ($json) use (&$structured) {
            $structured = $json->toArray();

            return $json->etc();
        });
    expect($structured)->toBe($expected);

    expect(Artisan::call('molly:seam', ['operation' => 'coverage']))->toBe(0);
    $output = Artisan::output();
    expect($output)->toContain('620 cells from 155 catalogue rows')
        ->and($output)->toContain('All 5 coverage checks pass')
        ->and($output)->toContain('routing-validation-auth');
});
