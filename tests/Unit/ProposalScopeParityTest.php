<?php

use Sifrious\Molly\Actions\GenerateChanges;

/*
 * The multi-file apply in crates/molly-run reads the same expected.json, so a change to
 * GenerateChanges::validateProposal that is not regenerated into the corpus fails here and in
 * cargo test.
 */
it('decides every case in the proposal scope corpus the way the corpus records', function () {
    $root = dirname(__DIR__, 2);
    $dir = $root.'/resources/parity/proposal-scope';
    $manifest = json_decode((string) file_get_contents($dir.'/expected.json'), true, flags: JSON_THROW_ON_ERROR);

    expect($manifest['source_sha256'])
        ->toBe(hash_file('sha256', $root.'/src/Actions/GenerateChanges.php'))
        ->and($manifest['cases'])->not->toBeEmpty()
        ->and(count($manifest['cases']))->toBe(count(glob($dir.'/cases/*.json')));

    $action = (new ReflectionClass(GenerateChanges::class))->newInstanceWithoutConstructor();
    $validate = new ReflectionMethod(GenerateChanges::class, 'validateProposal');

    foreach ($manifest['cases'] as $case) {
        $input = json_decode((string) file_get_contents($dir.'/'.$case['file']), true, flags: JSON_THROW_ON_ERROR);

        try {
            $proposal = isset($input['proposal_text'])
                ? json_decode($input['proposal_text'], true, 512, JSON_THROW_ON_ERROR)
                : $input['proposal'];
            $validate->invoke($action, $proposal, array_fill_keys($input['authorized_files'], null), $input['required_test'], false, null);
            $decided = 'accepted';
        } catch (RuntimeException $error) {
            $decided = strstr($error->getMessage(), ':', true) ?: $error->getMessage();
        }

        expect($decided)->toBe($case['expected'], $case['file']);
    }
});
