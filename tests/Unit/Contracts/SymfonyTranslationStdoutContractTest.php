<?php

use Composer\Semver\Semver;

it('excludes Symfony Translation releases whose startup diagnostic corrupts JSON stdout', function () {
    $root = dirname(__DIR__, 3);
    $manifest = json_decode(file_get_contents($root.'/composer.json'), true, flags: JSON_THROW_ON_ERROR);
    $lock = json_decode(file_get_contents($root.'/composer.lock'), true, flags: JSON_THROW_ON_ERROR);
    $conflict = $manifest['conflict']['symfony/translation'] ?? null;
    $this->assertIsString($conflict, 'Affected Symfony Translation releases must not resolve because their startup deprecation corrupts Molly JSON stdout.');

    foreach (['6.4.0', '6.4.2', '7.0.0', '7.0.2'] as $version) {
        expect(Semver::satisfies($version, $conflict))->toBeTrue();
    }

    $lockedVersions = array_column($lock['packages'], 'version', 'name');
    foreach (['6.4.3', '7.0.3', '7.1.0', $lockedVersions['symfony/translation']] as $version) {
        expect(Semver::satisfies($version, $conflict))->toBeFalse();
    }
});
