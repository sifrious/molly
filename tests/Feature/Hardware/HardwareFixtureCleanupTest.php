<?php

use Illuminate\Filesystem\Filesystem;
use Symfony\Component\Process\Process;

it('removes hardware replay workspaces when the isolated Pest case ends', function (): void {
    $root = dirname(__DIR__, 3);
    $scratch = sys_get_temp_dir().'/molly-fixture-cleanup-'.bin2hex(random_bytes(8));
    expect(mkdir($scratch, 0700))->toBeTrue();

    try {
        $sentinel = $scratch.'/molly-hardware-unrelated';
        expect(mkdir($sentinel, 0700))->toBeTrue();
        file_put_contents($sentinel.'/keep.txt', 'not owned by a replay');
        $process = new Process([
            PHP_BINARY, '-d', 'sys_temp_dir='.$scratch, $root.'/vendor/bin/pest',
            '--colors=never', '--do-not-cache-result',
            'tests/Feature/Hardware/InspectHardwareTest.php',
            '--filter=extracts the expected facts from each simulated fixture',
        ], $root, timeout: 30);
        $process->mustRun();

        expect($process->getOutput())->toContain('passed')
            ->and(file_get_contents($sentinel.'/keep.txt'))->toBe('not owned by a replay');
        $this->assertSame([$sentinel], glob($scratch.'/molly-hardware-*', GLOB_ONLYDIR), 'Hardware fixture replay must leave no owned workspace behind.');
    } finally {
        (new Filesystem)->deleteDirectory($scratch);
    }
});
