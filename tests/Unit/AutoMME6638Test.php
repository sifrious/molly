<?php

use Sifrious\Molly\Verification\PestTestAuthoring;

test('event listeners adapter rejects a generated test that uses Event::fake to suppress the listener under test', function (): void {
    $content = <<<'PHP'
<?php

it('dispatches the listener through actual app registration', function () {
    Event::fake();
    expect(true)->toBeTrue();
});
PHP;

    $issues = app(PestTestAuthoring::class)->issues($content);

    expect($issues)->not->toBeEmpty()
        ->and(implode(' ', $issues))->toContain('Event::fake');
});
