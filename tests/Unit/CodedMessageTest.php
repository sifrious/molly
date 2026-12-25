<?php

use Sifrious\Molly\Acceptance\BloomProgrammaticAssertions;
use Sifrious\Molly\Actions\CheckModelReadiness;
use Sifrious\Molly\Actions\FingerprintRunFailure;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\CodedMessage;
use Sifrious\Molly\Console\MollyTaskCommand;
use Sifrious\Molly\Execution\RunRecord;
use Sifrious\Molly\Seams\SeamError;

/*
 * Many messages of Molly start with a code: "WORKSPACE_BUSY: Another run holds the lock."
 * CodedMessage::split() is the one place that knows what such a code looks like.
 */

require_once __DIR__.'/../Support/SourceCode.php';

it('splits a message into its code and its text', function (string $message, ?string $code, string $text): void {
    expect(CodedMessage::split($message))->toBe([$code, $text]);
})->with([
    'a code' => ['WORKSPACE_BUSY: Another run holds the lock.', 'WORKSPACE_BUSY', 'Another run holds the lock.'],
    'a code with digits' => ['M04_FAILED: The check failed.', 'M04_FAILED', 'The check failed.'],
    'two letters' => ['IO: No.', 'IO', 'No.'],
    'text on two lines' => ["TESTS_FAILED: One\nTWO: three", 'TESTS_FAILED', "One\nTWO: three"],
    'no text' => ['CODE_ONLY: ', 'CODE_ONLY', ''],
    'no space' => ['WORKSPACE_BUSY:held', null, 'WORKSPACE_BUSY:held'],
    'a class' => ['PDO::prepare(): SQLSTATE[HY000]', null, 'PDO::prepare(): SQLSTATE[HY000]'],
    'one letter' => ['A: No.', null, 'A: No.'],
    'lower case' => ['busy: No.', null, 'busy: No.'],
    'a code on the second line' => ["One\nTWO: three", null, "One\nTWO: three"],
    'plain text' => ['It failed.', null, 'It failed.'],
    'nothing' => ['', null, ''],
]);

/** What each place that reads a code makes of a message. */
function codesReadFrom(string $message): array
{
    $private = fn (string $class, string $method, mixed ...$arguments): mixed => (new ReflectionMethod($class, $method))->invoke((new ReflectionClass($class))->newInstanceWithoutConstructor(), ...$arguments);

    return [
        'a refused start' => $private(StartTask::class, 'refusal', $message, false)['code'],
        'a failed run' => RunRecord::trace(['error' => $message], 'the-run', null)['verification']['reason'],
        'the fingerprint' => app(FingerprintRunFailure::class)->handle(['error' => $message])['inputs']['error'] ?? null,
        'the Bloom record' => $private(BloomProgrammaticAssertions::class, 'verifierRecord', ['verification_outcomes' => ['pest' => ['state' => 'ERROR']], 'error' => $message])['reason'] ?? null,
        'a seam error' => SeamError::from(new RuntimeException($message))->getMessage(),
        'the readiness check' => $private(CheckModelReadiness::class, 'timed', fn () => throw new RuntimeException($message))[2],
        'the console' => $private(MollyTaskCommand::class, 'diagnosticLine', $message),
    ];
}

it('reads the same code in every place', function (): void {
    expect(codesReadFrom('WORKSPACE_BUSY: Wait.'))->toBe([
        'a refused start' => 'WORKSPACE_BUSY',
        'a failed run' => 'WORKSPACE_BUSY',
        'the fingerprint' => 'WORKSPACE_BUSY',
        'the Bloom record' => 'WORKSPACE_BUSY',
        'a seam error' => 'WORKSPACE_BUSY: Wait.',
        'the readiness check' => 'WORKSPACE_BUSY: Wait.',
        'the console' => 'WORKSPACE_BUSY: Wait.',
    ]);
});

it('reads no code from the name of a class', function (): void {
    $message = 'PDO::prepare(): It failed.';

    expect(codesReadFrom($message))->toBe([
        'a refused start' => 'COMMAND_FAILED',
        'a failed run' => 'VERIFICATION_NOT_RUN',
        'the fingerprint' => null,
        'the Bloom record' => null,
        'a seam error' => 'ENVIRONMENT_UNAVAILABLE: '.$message,
        'the readiness check' => 'READINESS_STEP_FAILED: '.$message,
        'the console' => 'COMMAND_FAILED: '.$message,
    ]);
});

it('keeps the fingerprint that an older version saved for a failure', function (): void {
    expect(app(FingerprintRunFailure::class)->handle(['error' => 'WORKSPACE_BUSY: Another run holds the lock.', 'verification' => ['reason' => 'tests_failed']])['digest'])
        ->toBe('e743d44691ccaae3c29c09290171a3dac6092ce38ef171c4c7dd41573d8e36f3');
});

it('knows what a code looks like in one place', function (): void {
    // The pattern of a code, a cut at its colon, and a code that is compared with its colon.
    $patterns = mollySourceMatches('/\[A-Z\]\[A-Z0-9_\]\+\)?:|\[A-Z_\]\+:|strtok\([^;]*\'[: ]+\'\)|\'[A-Z][A-Z0-9_]+: ?\'\)/');

    expect(array_map(count(...), $patterns))->toBe(['CodedMessage.php' => 1]);
});

it('writes a space after the code of every message', function (): void {
    $coded = 0;
    $refused = [];
    foreach (new RecursiveIteratorIterator(new RecursiveDirectoryIterator(dirname(__DIR__, 2).'/src', FilesystemIterator::SKIP_DOTS)) as $file) {
        foreach ($file->getExtension() === 'php' ? token_get_all(file_get_contents($file->getPathname())) : [] as $token) {
            $text = match ($token[0]) {
                T_CONSTANT_ENCAPSED_STRING => substr($token[1], 1, -1),
                T_ENCAPSED_AND_WHITESPACE => $token[1],
                default => '',
            };
            if (preg_match('/\A[A-Z][A-Z0-9_]+:(?!:)/', $text) === 1) {
                $coded++;
                if (CodedMessage::split($text)[0] === null) {
                    $refused[] = $file->getFilename().':'.$token[2].' '.$text;
                }
            }
        }
    }

    expect($refused)->toBe([])->and($coded)->toBeGreaterThan(600);
});
