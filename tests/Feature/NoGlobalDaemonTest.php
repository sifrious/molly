<?php

use Illuminate\Support\Facades\File;
use Symfony\Component\Process\Process;

/*
 * The CLI workflow needs no Bloom, no Herd service, and no queue worker. Each command here runs
 * under `env -i` with an empty HOME and a PATH that holds only a php link, /usr/bin, and /bin, so
 * no variable or program of the developer's machine reaches it. While molly:start runs, the test
 * lists the host's processes. Every process that names the fixture must descend from that
 * molly:start, and none of them may be a queue worker, Bloom, or a Herd service. The fixture
 * also holds one queued start job that nothing may reserve.
 */

afterEach(function (): void {
    if (isset($this->command)) {
        $this->command['shell']->stop(0);
        foreach (processGroupMembers($this->command['pid']) as $pid) {
            @posix_kill($pid, SIGKILL);
        }
    }
    foreach ([$this->root ?? null, $this->host ?? null] as $directory) {
        if ($directory !== null) {
            File::deleteDirectory($directory);
        }
    }
});

/**
 * The command line that runs artisan in $root with only HOME, MOLLY_HOME, and PATH set.
 *
 * @param  list<string>  $arguments
 * @return list<string>
 */
function withoutHostEnvironment(string $host, string $root, array $arguments): array
{
    return ['/usr/bin/env', '-i', 'HOME='.$host.'/home', 'MOLLY_HOME='.$host.'/molly', 'PATH='.$host.'/bin:/usr/bin:/bin', $host.'/bin/php', $root.'/artisan', ...$arguments, '--json', '--no-interaction'];
}

/** @return array<int, array{ppid: int, command: string}> every process on the host, by pid */
function processInventory(): array
{
    $listing = new Process(['ps', '-A', '-o', 'pid=,ppid=,command=']);
    $listing->run();
    $processes = [];
    foreach (explode("\n", $listing->getOutput()) as $line) {
        if (preg_match('/^\s*(\d+)\s+(\d+)\s+(.+)$/', $line, $match) === 1) {
            $processes[(int) $match[1]] = ['ppid' => (int) $match[2], 'command' => $match[3]];
        }
    }

    return $processes;
}

it('runs the CLI workflow with no queue worker, Bloom, or Herd service among its processes', function (): void {
    $this->root = $root = queuedExecutionFixture(testSleep: 1, testTimeout: 60);
    $this->host = $host = sys_get_temp_dir().'/molly-host-'.bin2hex(random_bytes(8));
    File::ensureDirectoryExists($host.'/home');
    File::ensureDirectoryExists($host.'/bin');
    symlink(PHP_BINARY, $host.'/bin/php');
    $taskId = queuedExecutionState($root)['task']['id'];
    $fixture = basename($root);
    $run = function (array $arguments) use ($host, $root): array {
        $process = new Process(withoutHostEnvironment($host, $root, $arguments), $root, timeout: 60);
        $process->run();
        expect($process->getExitCode())->toBe(0, implode(' ', $arguments).': '.$process->getOutput().$process->getErrorOutput());

        return json_decode($process->getOutput(), true, flags: JSON_THROW_ON_ERROR);
    };

    expect(array_column($run(['molly:tasks'])['tasks'], 'status', 'id'))->toBe([$taskId => 'pending']);

    $this->command = $command = startInOwnProcessGroup(withoutHostEnvironment($host, $root, ['molly:start', $taskId]), $root, $root.'/storage/start');
    $tree = [$command['pid'] => true];
    $seen = [];
    while ($command['shell']->isRunning()) {
        $inventory = processInventory();
        // A parent appears before its child in most listings, but not all, so repeat until no pid is added.
        do {
            $added = false;
            foreach ($inventory as $pid => $process) {
                if (! isset($tree[$pid]) && isset($tree[$process['ppid']])) {
                    $tree[$pid] = $added = true;
                }
            }
        } while ($added);
        foreach ($inventory as $pid => $process) {
            if (isset($tree[$pid]) || (str_contains($process['command'], $fixture) && ! str_contains($process['command'], '/bin/sh -c '))) {
                // ps prints an exited process as its name in brackets, with no arguments. Keep the command line it had.
                $seen[$pid] = preg_match('/^[(\[]/', $process['command']) === 1 ? ($seen[$pid] ?? $process['command']) : $process['command'];
            }
        }
        usleep(20000);
    }
    $output = json_decode((string) file_get_contents($root.'/storage/start.out'), true);

    expect(trim((string) file_get_contents($root.'/storage/start.exit')))->toBe('0', (string) file_get_contents($root.'/storage/start.err'))
        ->and($output['status'])->toBe('completed')
        ->and(array_column($output['report']['branches'], 'status', 'kind'))->toBe(['verification' => 'passed', 'review' => 'passed'])
        ->and($output['report']['verification']['tests'])->toBe(1);

    // The inventory saw the run's own children, so an empty result below is not a blind listing.
    expect(implode("\n", $seen))->toContain('molly:start')->toContain('molly:check')->toContain('/vendor/bin/pest');
    expect(array_diff_key($seen, $tree))->toBe([])
        ->and(preg_grep('/queue:(work|listen)|horizon|molly:worker|Bloom|Herd\.app|nginx|php-fpm|dnsmasq/i', $seen))->toBe([]);

    expect($run(['molly:task', $taskId])['status'])->toBe('completed')
        ->and($run(['molly:inspect', $taskId])['inspection']['task']['status'])->toBe('completed')
        ->and($run(['molly:worker', 'status', '--workspace='.$root])['state'])->toBe('stopped');

    $jobs = (new PDO('sqlite:'.$root.'/database.sqlite'))->query('select attempts, reserved_at from jobs')->fetchAll(PDO::FETCH_ASSOC);
    expect($jobs)->toBe([['attempts' => 0, 'reserved_at' => null]])
        ->and(is_file($root.'/.molly/worker/worker.json'))->toBeFalse()
        ->and(processesMentioning($fixture))->toBe([])
        ->and(File::exists($host.'/home/Library'))->toBeFalse();
});
