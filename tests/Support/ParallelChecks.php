<?php

use Sifrious\Molly\Actions\EvaluateChanges;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Workspace;

/**
 * A workspace for EvaluateChanges whose artisan and vendor/bin/pest are fakes. The file mode in the
 * workspace says how the review and Pest behave: pass, cancel, stubborn_cancel, test_timeout,
 * review_timeout, review_fail, missing_junit or wrapper_crash.
 */
function parallelCheckWorkspace(string $mode = 'pass'): string
{
    $directory = sys_get_temp_dir().'/molly-parallel-'.bin2hex(random_bytes(8));
    mkdir($directory.'/vendor/bin', 0700, true);
    file_put_contents($directory.'/mode', $mode);
    $autoload = var_export(dirname(__DIR__, 2).'/vendor/autoload.php', true);
    file_put_contents($directory.'/artisan', '<?php require '.$autoload.';'.<<<'PHPCHILD'
$app = Orchestra\Testbench\Foundation\Application::create(options: ['extra' => ['dont-discover' => ['*']]]);
$kernel = $app->make(Illuminate\Contracts\Console\Kernel::class);
$kernel->bootstrap();
$app->register(Laravel\Ai\AiServiceProvider::class);
$kernel->registerCommand(new Sifrious\Molly\Console\MollyCheckCommand);
Illuminate\Support\Facades\Http::preventStrayRequests();
Sifrious\Molly\Agents\TarpitReviewer::fake(function ($prompt, $attachments, $provider, $model) {
    $directory = getcwd();
    file_put_contents($directory.'/review-start', json_encode(['pid' => getmypid(), 'prompt' => json_decode($prompt, true), 'model' => $model]));
    $deadline = microtime(true) + 5;
    while (! is_file($directory.'/verification-start') && microtime(true) < $deadline) {
        usleep(10000);
    }
    if (! is_file($directory.'/verification-start')) {
        throw new RuntimeException('Verification did not overlap review.');
    }
    $mode = file_get_contents($directory.'/mode');
    if (in_array($mode, ['cancel', 'stubborn_cancel', 'review_timeout'], true)) {
        sleep(30);
    }
    if ($mode === 'review_fail') {
        throw new RuntimeException('Model request failed.');
    }
    if ($mode === 'wrapper_crash') {
        $pid = (int) file_get_contents($directory.'/verification-start');
        $deadline = microtime(true) + 5;
        while (@posix_kill($pid, 0) && microtime(true) < $deadline) {
            usleep(10000);
        }
        if (@posix_kill($pid, 0)) {
            throw new RuntimeException('Pest remained alive while review was running.');
        }
    }
    $checks = array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'The supplied change uses the existing function.']);
    return ['checks' => $checks, 'findings' => []];
})->preventStrayPrompts();
exit($kernel->handle(new Symfony\Component\Console\Input\ArgvInput, new Symfony\Component\Console\Output\ConsoleOutput));
PHPCHILD);
    file_put_contents($directory.'/vendor/bin/pest', <<<'PHPPEST'
<?php
$directory = getcwd();
if (file_get_contents($directory.'/mode') === 'stubborn_cancel') {
    pcntl_async_signals(true);
    pcntl_signal(SIGTERM, SIG_IGN);
}
file_put_contents($directory.'/verification-start', (string) getmypid());
$deadline = microtime(true) + 5;
while (! is_file($directory.'/review-start') && microtime(true) < $deadline) {
    usleep(10000);
}
if (! is_file($directory.'/review-start')) {
    fwrite(STDERR, 'Review did not overlap verification.');
    exit(1);
}
$mode = file_get_contents($directory.'/mode');
if ($mode === 'wrapper_crash') {
    posix_kill(posix_getppid(), SIGKILL);
    sleep(30);
}
if (in_array($mode, ['cancel', 'stubborn_cancel', 'test_timeout'], true)) {
    sleep(30);
}
if ($mode === 'missing_junit') {
    exit(0);
}
$junit = $argv[array_search('--log-junit', $argv, true) + 1];
file_put_contents($junit, '<testsuite tests="1" assertions="2" file="tests/ExampleTest.php"><testcase name="proof" assertions="2" file="tests/ExampleTest.php"/></testsuite>');
PHPPEST);

    return $directory;
}

function runParallelChecks(string $directory, ?Closure $stop = null, ?Closure $recordBranches = null, ?RunSettings $settings = null, array $before = ['src/Example.php' => 'old'], array $after = ['src/Example.php' => 'new'], ?array $structure = null): array
{
    $base = app()->basePath();
    app()->setBasePath($directory);
    try {
        return (new Workspace($directory))->exclusively(fn (string $lease): array => app(EvaluateChanges::class)->handle('Use the existing function.', $directory, $before, $after, 'tests/ExampleTest.php', $directory.'/evidence', $settings ?? runSettings(), $stop, $lease, $recordBranches, structure: $structure));
    } finally {
        app()->setBasePath($base);
    }
}

/**
 * Put a docker program first on PATH, for this process and the checks it starts. It writes its arguments to
 * docker.log in $directory; `docker run` runs the command of its policy with the PHP of this computer, in the
 * workspace of the policy, as the container would.
 */
function withDockerOnPath(string $directory, Closure $test): mixed
{
    mkdir($directory.'/docker-bin');
    file_put_contents($directory.'/docker-bin/docker.php', '<?php
file_put_contents('.var_export($directory.'/docker.log', true).', implode(" ", array_slice($argv, 1))."\n", FILE_APPEND);
if (($argv[1] ?? "") !== "run") {
    exit(0);
}
$policy = json_decode(file_get_contents(end($argv)), true);
$process = proc_open([PHP_BINARY, ...array_slice($policy["command"], 1)], [STDIN, STDOUT, STDERR], $pipes, $policy["workspace"], ["TMPDIR" => $policy["tmp"], "PATH" => getenv("PATH")]);
exit(proc_close($process));
');
    file_put_contents($directory.'/docker-bin/docker', "#!/bin/sh\nexec ".escapeshellarg(PHP_BINARY).' '.escapeshellarg($directory.'/docker-bin/docker.php')." \"\$@\"\n");
    chmod($directory.'/docker-bin/docker', 0755);
    // Symfony Process gives a child $_ENV before the environment of this process.
    $path = getenv('PATH');
    $previous = [$_ENV['PATH'] ?? null, $_SERVER['PATH'] ?? null];
    putenv('PATH='.$directory.'/docker-bin:'.$path);
    $_ENV['PATH'] = $_SERVER['PATH'] = $directory.'/docker-bin:'.$path;
    try {
        return $test();
    } finally {
        putenv('PATH='.$path);
        [$_ENV['PATH'], $_SERVER['PATH']] = $previous;
        if ($previous[0] === null) {
            unset($_ENV['PATH']);
        }
    }
}
