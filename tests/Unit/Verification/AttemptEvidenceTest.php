<?php

use Sifrious\Molly\Verification\AttemptEvidence;

/*
 * A retry and the advice send a model a part of a saved report. AttemptEvidence holds the limits of
 * both, so a limit that changes here changes what leaves the machine.
 */

require_once __DIR__.'/../../Support/SourceCode.php';

it('cuts text to its bytes as JSON', function (string $text, int $bytes, string $cut): void {
    expect(AttemptEvidence::text($text, $bytes))->toBe($cut)
        ->and(strlen(json_encode($cut)))->toBeLessThanOrEqual($bytes);
})->with([
    'short text' => ['Hello', 32, 'Hello'],
    'text that just fits with its quotes' => [str_repeat('a', 30), 32, str_repeat('a', 30)],
    'one byte more is cut in half' => [str_repeat('a', 31), 32, str_repeat('a', 15)],
    'long text' => [str_repeat('a', 500), 32, str_repeat('a', 16)],
    'text that grows as JSON' => [str_repeat('"', 40), 32, str_repeat('"', 8)],
    'a character that does not fit whole' => ['aé', 4, 'a'],
    'bytes that are not UTF-8' => ["a\xFFb", 32, 'a?b'],
    'nothing' => ['', 32, ''],
]);

it('keeps each field of a finding to its limit', function (string $field, int $bytes): void {
    $finding = function (int $length) use ($field): ?string {
        $text = str_repeat('a', $length);
        $path = $field === 'path' ? $text : 'app/Greeting.php';

        return AttemptEvidence::findings([['path' => $path, $field => $text]], [$path])[0][$field] ?? null;
    };

    // Two bytes are the quotes of the JSON text.
    expect(strlen($finding($bytes - 2)))->toBe($bytes - 2)
        ->and(strlen($finding($bytes - 1)))->toBeLessThan($bytes - 2);
})->with([
    'code' => ['code', 8],
    'classification' => ['classification', 24],
    'severity' => ['severity', 16],
    'path' => ['path', 192],
    'problem' => ['problem', 384],
    'recommendation' => ['recommendation', 384],
]);

it('keeps a status to 32 bytes', function (): void {
    expect(AttemptEvidence::STATUS)->toBe(32);
});

it('keeps three findings about the given files, blocking ones first', function (): void {
    $finding = fn (string $problem, string $severity = 'warning', string $path = 'app/Greeting.php'): array => ['path' => $path, 'severity' => $severity, 'problem' => $problem];

    expect(array_column(AttemptEvidence::findings([
        $finding('first'), 'not a finding', $finding('another file', 'blocking', '.env'), ['problem' => 'no file', 'severity' => 'blocking'],
        $finding('second'), $finding('blocks', 'blocking'), $finding('also blocks', 'blocking'), $finding('third'),
    ], ['app/Greeting.php', 'app/Other.php']), 'problem'))->toBe(['blocks', 'also blocks', 'first'])
        ->and(AttemptEvidence::findings([$finding('first')], []))->toBe([])
        ->and(AttemptEvidence::findings([], ['app/Greeting.php']))->toBe([]);
});

it('keeps the known fields of a finding, and a line only when it is above zero', function (mixed $line, array $kept): void {
    $finding = ['line' => $line, 'evidence' => 'PRIVATE', 'problem' => 'It repeats.', 'recommendation' => ['not text'], 'code' => 'E', 'path' => 'app/Greeting.php'];

    expect(AttemptEvidence::findings([$finding], ['app/Greeting.php']))
        ->toBe([['code' => 'E', 'path' => 'app/Greeting.php', 'problem' => 'It repeats.', ...$kept]]);
})->with([
    'a line' => [7, ['line' => 7]],
    'the first line' => [1, ['line' => 1]],
    'line zero' => [0, []],
    'a line below zero' => [-2, []],
    'a line as text' => ['7', []],
    'no line' => [null, []],
]);

it('keeps the counts that are whole numbers, zero or more', function (): void {
    expect(AttemptEvidence::counts(['skipped' => 0, 'tests' => 5, 'assertions' => 4, 'failures' => 3, 'errors' => 2, 'status' => 'failed', 'duration' => 9]))
        ->toBe(['tests' => 5, 'assertions' => 4, 'failures' => 3, 'errors' => 2, 'skipped' => 0])
        ->and(AttemptEvidence::counts(['tests' => -1, 'assertions' => '4', 'failures' => 1.5, 'errors' => null]))->toBe([])
        ->and(AttemptEvidence::counts([]))->toBe([]);
});

it('has one table of limits and one way to cut text as JSON', function (): void {
    expect(array_keys(mollySourceMatches('/\'recommendation\' => \d+/')))->toBe(['Verification/AttemptEvidence.php'])
        ->and(array_keys(mollySourceMatches('/strlen\(json_encode\(\$value/')))->toBe(['Verification/AttemptEvidence.php'])
        // The journal prints the counts for a person. Nothing else picks them out of a report.
        ->and(array_keys(mollySourceMatches('/\[\'tests\', \'assertions\', \'failures\'/')))->toBe(['Journal/JournalRenderer.php', 'Verification/AttemptEvidence.php']);
});
