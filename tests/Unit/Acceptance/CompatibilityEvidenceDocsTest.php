<?php

it('distinguishes release evidence from untested compatibility in the matrix page', function (): void {
    $content = file_get_contents(dirname(__DIR__, 3).'/docs/compatibility.md');
    expect($content)->not->toContain('The fresh-application job installs', 'PHP 8.3, 8.4, and 8.5 on the locked dependencies', 'Laravel 12.69.2 and 13.33.0')
        ->and($content)->toContain('RC19', 'c520f649', 'macOS')
        ->and($content)->toMatch('/(?:manually|by hand)/i')
        ->and($content)->toMatch('/Linux[^.\n]*(?:not run|not tested)/i')
        ->and($content)->toMatch('/PHP 8\.3[^.\n]*(?:not run|not tested)/i');
});
