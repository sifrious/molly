<?php

use Sifrious\Molly\Execution\Isolation;

it('chooses the isolation from the image, Landlock and allow_unsafe', function (string $image, bool $landlock, bool $allowUnsafe, Isolation $isolation) {
    expect(Isolation::choose($image, $landlock, $allowUnsafe))->toBe($isolation);
})->with([
    'an image on a Mac' => ['molly-verifier:local', false, false, Isolation::Container],
    'an image next to allow_unsafe' => ['molly-verifier:local', false, true, Isolation::Container],
    'an image on Linux with Landlock' => ['molly-verifier:local', true, false, Isolation::Container],
    'an image, Landlock and allow_unsafe' => ['molly-verifier:local', true, true, Isolation::Container],
    'allow_unsafe on a Mac' => ['', false, true, Isolation::None],
    'allow_unsafe on Linux with Landlock' => ['', true, true, Isolation::None],
    'Landlock' => ['', true, false, Isolation::Landlock],
]);

it('refuses when nothing isolates and nobody allowed that', function () {
    expect(fn () => Isolation::choose('', false, false))
        ->toThrow(RuntimeException::class, 'SANDBOX_UNAVAILABLE: Molly cannot isolate the writer and Pest verifier on this host. Do not run the safe workflow here.');
});

it('keeps the values that reports store', function () {
    expect(array_map(fn (Isolation $isolation): string => $isolation->value, Isolation::cases()))->toBe(['landlock', 'container', 'none']);
});

it('says in one sentence how Pest ran', function (array $verification, string $sentence) {
    expect(Isolation::pest($verification))->toBe($sentence);
})->with([
    'passed without isolation' => [['status' => 'passed', 'isolation' => 'none'], "Pest passed without isolation: the code ran with your user's permissions."],
    'failed without isolation' => [['status' => 'failed', 'isolation' => 'none'], "Pest failed without isolation: the code ran with your user's permissions."],
    'passed in a container' => [['status' => 'passed', 'isolation' => 'container'], 'Pest passed in a Linux container, with Landlock inside.'],
    'failed in a container' => [['status' => 'failed', 'isolation' => 'container'], 'Pest failed in a Linux container, with Landlock inside.'],
    'passed in the Landlock sandbox' => [['status' => 'passed', 'isolation' => 'landlock'], 'Pest passed in the Landlock sandbox of this computer.'],
    'failed in the Landlock sandbox' => [['status' => 'failed', 'isolation' => 'landlock'], 'Pest failed in the Landlock sandbox of this computer.'],
    'a run of before this change' => [['status' => 'passed'], 'Pest passed. Whether it was isolated is not recorded.'],
    'a failed run of before this change' => [['status' => 'failed', 'tests' => 1], 'Pest failed. Whether it was isolated is not recorded.'],
    'an isolation nobody knows' => [['status' => 'passed', 'isolation' => 'chroot'], 'Pest passed. Whether it was isolated is not recorded.'],
    'an isolation that is no text' => [['status' => 'passed', 'isolation' => ['container']], 'Pest passed. Whether it was isolated is not recorded.'],
    'no Pest run' => [[], 'Pest did not run.'],
    'a status that is neither' => [['status' => 'not_run', 'isolation' => 'container'], 'Pest did not run.'],
]);
