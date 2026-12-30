<?php

use Illuminate\Filesystem\Filesystem;
use Symfony\Component\Process\Process;

it('removes only owned fake Rust core workspaces and captures after the bridge tests end', function (): void {
    $root = dirname(__DIR__, 2);
    $scratch = sys_get_temp_dir().'/molly-fixture-cleanup-'.bin2hex(random_bytes(8));
    expect(mkdir($scratch, 0700))->toBeTrue();

    $run = static function (string $temp, string $filter) use ($root): string {
        return (new Process([
            PHP_BINARY, '-d', 'sys_temp_dir='.$temp, $root.'/vendor/bin/pest',
            '--ci', '--colors=never', '--do-not-cache-result', 'tests/Feature/RustCoreBridgeTest.php',
            '--filter='.$filter,
        ], $root, timeout: 30))->mustRun()->getOutput();
    };

    try {
        $sentinelDir = $scratch.'/molly-core-fake-unrelated';
        $sentinelFile = $scratch.'/molly-core-request-unrelated.json';
        expect(mkdir($sentinelDir, 0700))->toBeTrue();
        file_put_contents($sentinelDir.'/keep.txt', 'not owned by the bridge fixture');
        file_put_contents($sentinelFile, 'not owned by the bridge capture');

        expect($run($scratch, 'uses the Rust answer when the binary is healthy|sends the contract envelope on stdin'))
            ->toContain('2 passed', '5 assertions')
            ->and(file_get_contents($sentinelDir.'/keep.txt'))->toBe('not owned by the bridge fixture')
            ->and(file_get_contents($sentinelFile))->toBe('not owned by the bridge capture');
        $this->assertSame([$sentinelDir, $sentinelFile], glob($scratch.'/molly-core-*'), 'The passing child must leave no owned executable or capture behind.');

        $spaced = $scratch.'/with a space';
        expect(mkdir($spaced, 0700))->toBeTrue()
            ->and($run($spaced, 'sends the contract envelope on stdin'))->toContain('1 passed', '4 assertions')
            ->and(glob($spaced.'/molly-core-*'))->toBe([]);
    } finally {
        (new Filesystem)->deleteDirectory($scratch);
    }
});
