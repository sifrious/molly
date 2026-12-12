<?php

use Sifrious\Molly\Settings\MollySettings;

it('documents the same settings in PHP and in the Rust crate', function () {
    $source = file_get_contents(dirname(__DIR__, 3).'/crates/molly-settings/src/settings.rs');

    expect(preg_match('/const DEFAULTS_JSON: &str = r#"(.*?)"#;/s', $source, $literal))->toBe(1)
        ->and(json_decode($literal[1], true, flags: JSON_THROW_ON_ERROR))->toBe(MollySettings::DEFAULTS);
});
