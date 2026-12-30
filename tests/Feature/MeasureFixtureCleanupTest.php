<?php

use Illuminate\Filesystem\Filesystem;
use Symfony\Component\Process\Process;

it('removes measure fixture workspaces when the isolated Pest cases end', function (): void {
    $root = dirname(__DIR__, 2);
    $scratch = sys_get_temp_dir().'/molly-fixture-cleanup-'.bin2hex(random_bytes(8));
    expect(mkdir($scratch, 0700))->toBeTrue();

    try {
        $sentinel = $scratch.'/molly-measure-unrelated';
        expect(mkdir($sentinel, 0700))->toBeTrue();
        file_put_contents($sentinel.'/keep.txt', 'not owned by the measure fixture');
        $process = new Process([
            PHP_BINARY, '-d', 'sys_temp_dir='.$scratch, $root.'/vendor/bin/pest',
            '--colors=never', '--do-not-cache-result',
            'tests/Unit/Actions/MeasureComplexityRestoreTest.php',
        ], $root, timeout: 30);
        $process->mustRun();

        expect($process->getOutput())->toContain('7 passed', '37 assertions')
            ->and(file_get_contents($sentinel.'/keep.txt'))->toBe('not owned by the measure fixture');
        $this->assertSame([$sentinel], glob($scratch.'/molly-measure-*', GLOB_ONLYDIR), 'Measure fixture tests must leave no owned workspace behind.');
    } finally {
        (new Filesystem)->deleteDirectory($scratch);
    }
});
