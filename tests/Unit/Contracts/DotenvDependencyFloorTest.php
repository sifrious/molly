<?php

use Composer\Semver\Semver;

it('requires the patched Dotenv API used for secret redaction and keeps the lock compatible', function () {
    $root = dirname(__DIR__, 3);
    $manifest = json_decode(file_get_contents($root.'/composer.json'), true, flags: JSON_THROW_ON_ERROR);
    $lock = json_decode(file_get_contents($root.'/composer.lock'), true, flags: JSON_THROW_ON_ERROR);
    $constraint = $manifest['require']['vlucas/phpdotenv'] ?? null;
    $this->assertIsString($constraint, 'Secret redaction requires a direct, patched phpdotenv dependency floor.');
    $locked = array_column($lock['packages'], 'version', 'name');

    expect(Semver::satisfies('5.6.1', $constraint))->toBeFalse()
        ->and(Semver::satisfies('5.7.0', $constraint))->toBeFalse()
        ->and(Semver::satisfies('5.8.0', $constraint))->toBeFalse()
        ->and(Semver::satisfies('5.8.1', $constraint))->toBeTrue()
        ->and(Semver::satisfies($locked['vlucas/phpdotenv'], $constraint))->toBeTrue();
});
