<?php

/*
 * The launch claim inventory for MME-5885 M01.5 must stay in step with the tests
 * and the manifest it names. bin/molly-acceptance-gate reads claims.json without a
 * source tree, so these checks cover what the gate cannot: that each named test exists.
 */

function launchClaims(): array
{
    return json_decode(file_get_contents(dirname(__DIR__, 3).'/docs/acceptance/claims.json'), true, flags: JSON_THROW_ON_ERROR);
}

it('maps launch claims only to tests that exist under the names the inventory gives', function (): void {
    $root = dirname(__DIR__, 3);
    $missing = [];
    foreach (launchClaims()['claims'] as $claim) {
        foreach ($claim['tests'] as $reference) {
            $source = is_file($root.'/'.$reference['file']) ? file_get_contents($root.'/'.$reference['file']) : '';
            if (preg_match('/^\s*(it|test)\(\x27'.preg_quote($reference['name'], '/').'\x27,/m', $source) !== 1) {
                $missing[] = "{$claim['id']}: {$reference['file']}: {$reference['name']}";
            }
        }
    }

    expect($missing)->toBe([]);
});

it('maps launch claims only to subcases the manifest has', function (): void {
    $manifest = json_decode(file_get_contents(dirname(__DIR__, 3).'/docs/acceptance/manifest.json'), true, flags: JSON_THROW_ON_ERROR);
    $known = [];
    foreach ($manifest['criteria'] as $criterion) {
        array_push($known, ...array_column($criterion['subcases'], 'id'));
    }
    $stale = [];
    foreach (launchClaims()['claims'] as $claim) {
        foreach (array_diff($claim['subcases'], $known) as $subcase) {
            $stale[] = "{$claim['id']}: {$subcase}";
        }
    }

    expect($stale)->toBe([]);
});

it('lists every launch claim without a test or subcase as unmapped', function (): void {
    $inventory = launchClaims();
    $unmapped = [];
    $counts = ['test' => 0, 'both' => 0, 'subcase' => 0, 'unmapped' => 0];
    foreach ($inventory['claims'] as $claim) {
        $mapping = match (true) {
            $claim['tests'] !== [] && $claim['subcases'] !== [] => 'both',
            $claim['tests'] !== [] => 'test',
            $claim['subcases'] !== [] => 'subcase',
            default => 'unmapped',
        };
        $counts[$mapping]++;
        if ($mapping === 'unmapped') {
            $unmapped[] = $claim['id'];
        }
        expect($claim['mapping'])->toBe($mapping, $claim['id']);
    }

    expect($inventory['unmapped'])->toBe($unmapped)
        ->and($inventory['counts'])->toBe($counts);
});
