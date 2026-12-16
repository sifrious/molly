<?php

use Sifrious\Molly\Complexity\Probes\ProbeResult;
use Sifrious\Molly\Complexity\Probes\ProbeStatus;
use Sifrious\Molly\Complexity\Structure\ReviewObservations;
use Sifrious\Molly\Complexity\Structure\StructureEvidence;

function reviewPacket(array $before, array $after): array
{
    return ReviewObservations::from(app(StructureEvidence::class)->compare($before, $after), $before, $after);
}

function longFunctionSource(int $bodyLines, string $name = 'greeting', string $extra = ''): string
{
    $body = '';
    for ($line = 1; $line <= $bodyLines; $line++) {
        $body .= "    \$parts[] = 'part {$line}';\n";
    }

    return "<?php\n\n{$extra}function {$name}(): string\n{\n{$body}    return implode('', \$parts);\n}\n";
}

it('gives the reviewer each crossing with its id, lines and change, bound to the snapshots', function () {
    $before = ['app/Greeting.php' => "<?php\n\nfunction greeting(): string\n{\n    return 'Hi';\n}\n"];
    $after = ['app/Greeting.php' => longFunctionSource(45)];

    $packet = reviewPacket($before, $after);

    expect($packet)->toBe([
        'version' => 1,
        'mode' => 'measured',
        'reason' => null,
        'analyzer' => 'molly-structure 1',
        'scope_digest' => StructureEvidence::scopeDigest($before, $after),
        'unmeasured_paths' => [],
        'observations' => [[
            'id' => $packet['observations'][0]['id'],
            'rule' => 'tarpit.f.function_length',
            'path' => 'app/Greeting.php',
            'symbol' => 'greeting',
            'change' => 'introduced',
            'threshold' => 40,
            'before' => ['value' => 4, 'lines' => [3, 6]],
            'after' => ['value' => 49, 'lines' => [3, 51]],
        ]],
        'omitted' => 0,
    ])->and($packet['observations'][0]['id'])->toMatch('/\Af-[0-9a-f]{16}\z/')
        ->and(ReviewObservations::problem($packet, $before, $after))->toBeNull();
});

it('never carries source text to the reviewer', function () {
    $secret = 'sk-live-'.str_repeat('7', 24);
    $after = ['app/Greeting.php' => longFunctionSource(45, extra: "// token {$secret}\nconst KEY = '{$secret}';\n\n")];

    $json = json_encode(reviewPacket(['app/Greeting.php' => null], $after));

    expect($json)->not->toContain($secret)
        ->and($json)->not->toContain('part 1');
});

it('says which files were not measured and why', function () {
    $before = ['app/Broken.php' => null, 'app/Greeting.php' => null];
    $after = ['app/Broken.php' => "<?php\nif (\n", 'app/Greeting.php' => longFunctionSource(45)];

    $packet = reviewPacket($before, $after);

    expect($packet['mode'])->toBe('partial')
        ->and($packet['reason'])->toBe('1 of 2 files could not be measured by every rule.')
        ->and($packet['unmeasured_paths'])->toBe(['app/Broken.php'])
        ->and(array_column($packet['observations'], 'path'))->toBe(['app/Greeting.php']);
});

it('reviews without measurements when the analyzer fails, and says so', function () {
    $before = ['app/Greeting.php' => '<?php'];
    $after = ['app/Greeting.php' => '<?php echo 1;'];
    $failed = new ProbeResult('tarpit_f', 'Tarpit F structure', '', ProbeStatus::Error, 'Tokenizer unavailable.', null, null, '', '', [], [], []);

    $packet = ReviewObservations::from($failed, $before, $after);

    expect($packet)->toMatchArray([
        'mode' => 'unmeasured',
        'reason' => 'Structure analysis failed: Tokenizer unavailable.',
        'analyzer' => null,
        'unmeasured_paths' => ['app/Greeting.php'],
        'observations' => [],
    ])->and(ReviewObservations::problem($packet, $before, $after))->toBeNull();
});

it('sends at most 64 observations, introduced first, and counts the rest', function () {
    $functions = '';
    for ($index = 1; $index <= 70; $index++) {
        $functions .= substr(longFunctionSource(41, 'f'.$index), strlen("<?php\n\n"))."\n";
    }
    $old = '';
    for ($index = 1; $index <= 70; $index++) {
        $old .= substr(longFunctionSource(41, 'old'.$index), strlen("<?php\n\n"))."\n";
    }
    $before = ['app/Old.php' => "<?php\n\n".$old, 'app/New.php' => null];
    $after = ['app/Old.php' => "<?php\n\n".$old, 'app/New.php' => "<?php\n\n".$functions];

    $packet = reviewPacket($before, $after);

    expect($packet['observations'])->toHaveCount(64)
        ->and(array_unique(array_column($packet['observations'], 'change')))->toBe(['introduced'])
        ->and($packet['mode'])->toBe('partial')
        ->and($packet['omitted'])->toBeGreaterThan(0)
        ->and($packet['reason'])->toContain('observations past the first 64 were left out');
});

it('refuses observations measured from other contents', function () {
    $before = ['app/Greeting.php' => null];
    $packet = reviewPacket($before, ['app/Greeting.php' => longFunctionSource(45)]);

    expect(ReviewObservations::problem($packet, $before, ['app/Greeting.php' => longFunctionSource(46)]))
        ->toStartWith('REVIEW_EVIDENCE_STALE:');
});

it('refuses packets that are not complete version 1 observations for the files under review', function (Closure $damage) {
    $before = ['app/Greeting.php' => null];
    $after = ['app/Greeting.php' => longFunctionSource(45)];

    expect(ReviewObservations::problem($damage(reviewPacket($before, $after)), $before, $after))
        ->toStartWith('REVIEW_EVIDENCE_INVALID:');
})->with([
    'another version' => fn () => fn (array $packet): array => [...$packet, 'version' => 2],
    'an extra key' => fn () => fn (array $packet): array => [...$packet, 'clean' => true],
    'measured with a reason' => fn () => fn (array $packet): array => [...$packet, 'reason' => 'Something was skipped.'],
    'partial without a reason' => fn () => fn (array $packet): array => [...$packet, 'mode' => 'partial'],
    'measured with unmeasured paths' => fn () => fn (array $packet): array => [...$packet, 'unmeasured_paths' => ['app/Greeting.php']],
    'an unmeasured path out of scope' => fn () => fn (array $packet): array => [...$packet, 'mode' => 'partial', 'reason' => 'One file.', 'unmeasured_paths' => ['config/app.php']],
    'an observation out of scope' => fn () => fn (array $packet): array => [...$packet, 'observations' => [[...$packet['observations'][0], 'path' => 'config/app.php']]],
    'a malformed id' => fn () => fn (array $packet): array => [...$packet, 'observations' => [[...$packet['observations'][0], 'id' => 'f-1']]],
    'a repeated id' => fn () => fn (array $packet): array => [...$packet, 'observations' => [$packet['observations'][0], $packet['observations'][0]]],
    'an unknown rule' => fn () => fn (array $packet): array => [...$packet, 'observations' => [[...$packet['observations'][0], 'rule' => 'tarpit.f.cyclomatic']]],
    'too many observations' => fn () => fn (array $packet): array => [...$packet, 'observations' => array_map(fn (int $index): array => [...$packet['observations'][0], 'id' => sprintf('f-%016x', $index)], range(1, 65))],
    'a malformed digest' => fn () => fn (array $packet): array => [...$packet, 'scope_digest' => 'abc'],
    'not an array' => fn () => fn (array $packet): string => 'measured',
]);

it('accepts only citations of observations it gave, in the files they are about', function (array $finding, bool $matches) {
    $before = ['app/Copy.php' => null, 'app/Greeting.php' => null];
    $block = '';
    for ($line = 1; $line <= 6; $line++) {
        $block .= "    \$total += {$line} * \$rate;\n";
    }
    $after = [
        'app/Copy.php' => "<?php\n\nfunction copy(\$rate)\n{\n    \$total = 0;\n{$block}    return \$total;\n}\n",
        'app/Greeting.php' => longFunctionSource(45, extra: "function original(\$rate)\n{\n    \$total = 0;\n{$block}    return \$total;\n}\n\n"),
    ];
    $packet = reviewPacket($before, $after);
    $ids = array_column($packet['observations'], 'id', 'rule');
    $cited = array_map(fn (string $rule): string => $ids[$rule] ?? $rule, $finding['observations']);

    expect(ReviewObservations::citationsMatch([[...$finding, 'observations' => $cited]], $packet))->toBe($matches);
})->with([
    'its own file' => [['path' => 'app/Greeting.php', 'observations' => ['tarpit.f.function_length']], true],
    'a place the copy appears' => [['path' => 'app/Copy.php', 'observations' => ['tarpit.f.duplicate_block']], true],
    'the other place the copy appears' => [['path' => 'app/Greeting.php', 'observations' => ['tarpit.f.duplicate_block']], true],
    'another file' => [['path' => 'app/Copy.php', 'observations' => ['tarpit.f.function_length']], false],
    'an id it never gave' => [['path' => 'app/Greeting.php', 'observations' => ['f-0000000000000000']], false],
    'no citation' => [['path' => 'app/Greeting.php', 'observations' => []], true],
]);
