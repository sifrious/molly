<?php

it('documents where browser task commands end and how to complete the remaining steps', function (): void {
    $content = file_get_contents(dirname(__DIR__, 3).'/docs/web-interface.md');
    $start = strpos($content, '## Start a task from the browser');
    expect($start)->not->toBeFalse();
    $section = substr($content, $start);
    $section = substr($section, 0, strpos($section, "\n## ", 1) ?: strlen($section));

    expect($section)->toContain('Needs You', 'molly:lock-test', 'molly:approve', 'queue:work', '/molly/runs/{run}', 'receipts');
});
