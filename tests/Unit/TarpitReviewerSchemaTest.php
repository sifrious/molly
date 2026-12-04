<?php

use Illuminate\JsonSchema\JsonSchemaTypeFactory;
use Sifrious\Molly\Agents\TarpitReviewer;

it('asks the model for non-empty evidence on every check', function () {
    $schema = (new TarpitReviewer)->schema(new JsonSchemaTypeFactory);

    foreach (range('A', 'G') as $code) {
        $check = $schema['checks']->toArray()['properties'][$code];

        expect($check['properties']['evidence']['minLength'] ?? null)->toBe(1, "check $code");
    }
});

it('asks the model for the structure observations each finding relies on', function () {
    $schema = (new TarpitReviewer)->schema(new JsonSchemaTypeFactory);
    $finding = $schema['findings']->toArray()['items'];

    expect($finding['properties']['observations']['type'])->toBe('array')
        ->and($finding['properties']['observations']['items']['type'])->toBe('string')
        ->and($finding['required'])->toContain('observations');
});
