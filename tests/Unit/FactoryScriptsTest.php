<?php

use Symfony\Component\Process\ExecutableFinder;
use Symfony\Component\Process\Process;

/*
 * The scripts of the Factory pages have their own tests in tests/js, for the test runner of Node.
 * This test runs them, so tests/Unit and the push gate run them too. Each test name is listed, so
 * a test that did not run is visible in the output.
 */
it('passes the tests of the Factory page scripts', function () {
    $root = dirname(__DIR__, 2);
    $node = (new ExecutableFinder)->find('node');
    if ($node === null || ! is_file($root.'/node_modules/vite/package.json')) {
        $this->markTestSkipped('tests/js did not run: node or node_modules is missing. Run npm ci.');
    }

    $process = new Process([$node, '--import', './tests/js/jsx.mjs', '--test', '--test-reporter=tap', 'tests/js/*.test.mjs'], $root, ['NODE_ENV' => 'test']);
    $process->setTimeout(120);
    $process->run();
    $output = $process->getOutput().$process->getErrorOutput();

    preg_match('/^# pass (\d+)$/m', $output, $passed);
    preg_match('/^# fail (\d+)$/m', $output, $failed);
    expect($process->getExitCode())->toBe(0, $output)
        ->and((int) ($failed[1] ?? -1))->toBe(0, $output)
        ->and((int) ($passed[1] ?? 0))->toBeGreaterThan(10, $output);
});
