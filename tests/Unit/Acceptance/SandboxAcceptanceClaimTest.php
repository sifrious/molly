<?php

it('keeps the no-sandbox acceptance claim linked to real current evidence', function (): void {
    $root = dirname(__DIR__, 3);
    $inventory = json_decode(file_get_contents($root.'/docs/acceptance/claims.json'), true, flags: JSON_THROW_ON_ERROR);
    $claim = array_column($inventory['claims'], null, 'id')['C029'];

    $this->assertStringNotContainsString('until isolation is turned off', $claim['text'], 'C029 must not say that disabling isolation is the only option.');
    expect($claim['text'])->toContain('no container is configured', 'diagnostics override is off', 'sandbox_unavailable', 'molly:start refuses', 'Linux container can preserve isolation')
        ->and($claim['note'])->toContain('simulated', 'not a real container run');

    $wantedNames = [
        'keeps the checks of a host without an image',
        'passes an image that a trial container ran in',
        'leaves an abandoned task failed and retryable when its retry is refused',
    ];
    expect(array_column($claim['tests'], 'name'))->toEqualCanonicalizing($wantedNames);
    foreach ($claim['tests'] as $reference) {
        $source = file_get_contents($root.'/'.$reference['file']);
        expect($source)->toMatch('/^it\(\x27'.preg_quote($reference['name'], '/').'\x27,\s*function\b/m');
    }

    $citations = [];
    foreach ($claim['sources'] as $reference) {
        $citations[] = file($root.'/'.$reference['file'])[$reference['line'] - 1] ?? '';
    }
    expect(implode("\n", $citations))->toContain('sandbox_unavailable', 'Landlock then applies inside the container', 'never runs Pest without isolation in place of the container');
});
