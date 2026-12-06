<?php

use Sifrious\Molly\Complexity\Support\LineClassifier;

/*
 * The Rust port in crates/molly-complexity reads the same expected.json, so a change to
 * LineClassifier that is not regenerated into the corpus fails here and in cargo test.
 */
it('counts every case in the Rust parity corpus the way the corpus records', function () {
    $root = dirname(__DIR__, 2);
    $dir = $root.'/resources/parity/line-classifier';
    $manifest = json_decode((string) file_get_contents($dir.'/expected.json'), true, flags: JSON_THROW_ON_ERROR);

    expect($manifest['source_sha256'])
        ->toBe(hash_file('sha256', $root.'/src/Complexity/Support/LineClassifier.php'))
        ->and($manifest['cases'])->not->toBeEmpty()
        ->and(count($manifest['cases']))->toBe(count(glob($dir.'/cases/*.txt')));

    $classifier = new LineClassifier;

    foreach ($manifest['cases'] as $case) {
        expect($classifier->count((string) file_get_contents($dir.'/'.$case['file']), $case['profile']))
            ->toBe($case['expected'], $case['file']);
    }
});
