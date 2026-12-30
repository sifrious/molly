<?php

/*
 * M01.6: no untested platform is advertised as verified.
 *
 * The RC19 record in docs/compatibility.md is the only release evidence: one
 * macOS (Apple silicon) host, the package suite on PHP 8.4.23, and fresh
 * installs on PHP 8.4.23 and 8.5.12. Linux, PHP 8.3, Intel and Windows have
 * no run behind them, so no page and no inventory entry may call them tested.
 */

function platformClaimRoot(): string
{
    return dirname(__DIR__, 3);
}

function platformClaims(): array
{
    $inventory = json_decode(file_get_contents(platformClaimRoot().'/docs/acceptance/claims.json'), true, flags: JSON_THROW_ON_ERROR);

    return array_filter($inventory['claims'], fn (array $claim): bool => $claim['category'] === 'platform');
}

/** Sentences that name a platform without evidence next to a word that says it was verified. */
function unevidencedPlatformAdvertisements(string $text): array
{
    $found = [];
    foreach (preg_split('/(?<=[.;!?|])\s+|\n/', $text) as $sentence) {
        if (preg_match('/\b(?:Linux|Ubuntu|PHP 8\.3|Intel|x86_64|Windows)\b/i', $sentence) !== 1) {
            continue;
        }
        if (preg_match('/\b(?:tested|verified|supported|pass(?:es|ed)?|runs? on)\b/i', $sentence) !== 1) {
            continue;
        }
        if (preg_match('/\b(?:not|never|no)\b/i', $sentence) === 1) {
            continue;
        }
        $found[] = trim($sentence);
    }

    return $found;
}

it('finds an untested platform advertised as verified and accepts a stated gap', function (): void {
    expect(unevidencedPlatformAdvertisements('PHP 8.3, 8.4, and 8.5 are supported.'))->toHaveCount(1)
        ->and(unevidencedPlatformAdvertisements('The Landlock sandbox tests run on Linux and skip on macOS'))->toHaveCount(1)
        ->and(unevidencedPlatformAdvertisements('Molly is verified on Windows; macOS passed.'))->toBe(['Molly is verified on Windows;'])
        ->and(unevidencedPlatformAdvertisements('PHP 8.3 was not tested in RC19. Native Linux lanes were not run for RC19.'))->toBe([])
        ->and(unevidencedPlatformAdvertisements('One macOS lane passed: PHP 8.4.23 with the locked dependencies.'))->toBe([]);
});

it('advertises no untested platform as verified in the published pages', function (): void {
    $inventory = json_decode(file_get_contents(platformClaimRoot().'/docs/acceptance/claims.json'), true, flags: JSON_THROW_ON_ERROR);

    foreach ($inventory['sources'] as $page) {
        $text = strip_tags(file_get_contents(platformClaimRoot().'/'.$page));
        expect(unevidencedPlatformAdvertisements($text))->toBe([], $page.' calls a platform without release evidence tested, verified or supported.');
    }
});

it('limits every platform claim in the inventory to the cited page and the recorded evidence', function (): void {
    $claims = platformClaims();
    expect($claims)->not->toBeEmpty();

    foreach ($claims as $claim) {
        $id = $claim['id'];
        expect($claim['sources'])->not->toBeEmpty($id.' cites no page.')
            ->and(unevidencedPlatformAdvertisements($claim['text']))->toBe([], $id.' advertises a platform without release evidence.');

        foreach ($claim['sources'] as $reference) {
            $line = file(platformClaimRoot().'/'.$reference['file'])[$reference['line'] - 1] ?? '';
            expect(trim($line, " \t\n|-"))->not->toBe('', $id.' cites '.$reference['file'].':'.$reference['line'].', which holds no claim.');
        }

        preg_match_all('/[\w.\/-]+\.(?:yml|php|md|json)\b/', $claim['note'] ?? '', $paths);
        foreach ($paths[0] as $path) {
            if (! str_contains($path, '/')) {
                continue;
            }
            $candidates = [$path, 'tests/'.$path.'.php', 'tests/'.$path];
            $exists = array_filter($candidates, fn (string $candidate): bool => file_exists(platformClaimRoot().'/'.$candidate));
            expect($exists)->not->toBeEmpty($id.' names '.$path.' as evidence, and that file does not exist.');
        }
    }
});

it('cites the RC19 record for the PHP, Laravel, suite, install and sandbox claims', function (): void {
    $claims = array_column(platformClaims(), null, 'id');
    $cited = function (string $id) use ($claims): string {
        $lines = [];
        foreach ($claims[$id]['sources'] as $reference) {
            if ($reference['file'] === 'docs/compatibility.md') {
                $lines[] = file(platformClaimRoot().'/docs/compatibility.md')[$reference['line'] - 1];
            }
        }

        return implode("\n", $lines);
    };

    expect($cited('C006'))->toContain('PHP 8.3 was not tested in RC19')
        ->and($claims['C006']['text'])->toContain('PHP 8.3 was not tested in RC19')
        ->and($claims['C006']['subcases'])->toContain('M01.6')
        ->and($cited('C007'))->toContain('Composer allows Laravel 12 and 13')
        ->and($claims['C007']['subcases'])->toContain('M01.6')
        ->and($cited('C033'))->toContain('skipped on macOS', 'Native Linux lanes were not run for RC19')
        ->and($claims['C033']['text'])->toContain('Linux lanes were not run')
        ->and($cited('C108'))->toContain('One of ten macOS lanes passed', 'PHP 8.4.23')
        ->and($claims['C108']['text'])->toContain('one of ten macOS', 'PHP 8.4.23', 'not verified')
        ->and($cited('C109'))->toContain('16/16', 'No model was run')
        ->and($claims['C109']['text'])->toContain('macOS', '16/16')
        ->and($claims)->not->toHaveKey('C110');
});
