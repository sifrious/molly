<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Execution\Container;
use Sifrious\Molly\Execution\Docker;

beforeEach(function () {
    $root = sys_get_temp_dir().'/molly-docker-'.Str::uuid();
    File::ensureDirectoryExists($root.'/workspace');
    File::ensureDirectoryExists($root.'/evidence/pest-a1');
    File::ensureDirectoryExists($root.'/evidence/pest-b2');
    File::put($root.'/evidence/junit.xml', '');
    $this->root = realpath($root);
    $this->workspace = $this->root.'/workspace';
    $this->evidence = $this->root.'/evidence';
    $this->docker = new Docker;
    $this->processes = [];
});

afterEach(fn () => File::deleteDirectory($this->root));

/** Answer every docker command by its verb (`version`, `inspect`, `rm`), and keep each process. */
function answerDockerClient(object $test, array $answers = []): void
{
    Process::fake(function (PendingProcess $process) use ($test, $answers) {
        $verb = $process->command[1] === 'image' ? 'inspect' : $process->command[1];
        $test->processes[] = ['verb' => $verb, 'command' => $process->command, 'path' => $process->path];

        return isset($answers[$verb]) ? $answers[$verb]() : Process::result();
    });
}

/** A result of Sandbox::run. */
function containerResult(int $exitCode, string $error = '', bool $timedOut = false): array
{
    return ['exit_code' => $exitCode, 'output' => '', 'error' => $error, 'timed_out' => $timedOut, 'isolation' => 'container'];
}

it('runs the client of Docker in the root directory with the time it is given', function () {
    $client = $this->docker->client(42);

    expect($client->path)->toBe('/')
        ->and($client->timeout)->toBe(42);
});

it('asks Docker for its version and the image, in the root directory, and starts no container without a run', function () {
    answerDockerClient($this);

    expect($this->docker->problem('molly-verifier:local', $this->workspace, null))->toBeNull()
        ->and($this->processes)->toBe([
            ['verb' => 'version', 'command' => ['docker', 'version', '--format', '{{.Server.Version}}'], 'path' => '/'],
            ['verb' => 'inspect', 'command' => ['docker', 'image', 'inspect', '--format', '{{.Id}}', 'molly-verifier:local'], 'path' => '/'],
        ])
        ->and(glob(storage_path('molly/container-check-*')))->toBe([]);
});

it('names the problem of Docker or of the image with its code and its repair', function (array $answers, string $message) {
    answerDockerClient($this, $answers);
    $runs = 0;

    expect($this->docker->problem('molly-verifier:local', $this->workspace, function () use (&$runs) {
        $runs++;

        return containerResult(0);
    }))->toBe($message)
        ->and($runs)->toBe(0);
})->with([
    'Docker is stopped' => [
        ['version' => fn () => Process::result('', "Cannot connect to the Docker daemon at unix:///Users/ada/.colima/default/docker.sock. Is the docker daemon running?\nmore", 1)],
        'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer (Cannot connect to the Docker daemon at unix:///Users/ada/.colima/default/docker.sock. Is the docker daemon running?). Start Docker, or clear MOLLY_SANDBOX_CONTAINER.',
    ],
    'Docker is not installed' => [
        ['version' => fn () => Process::result('', 'sh: docker: command not found', 127)],
        'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer (sh: docker: command not found). Start Docker, or clear MOLLY_SANDBOX_CONTAINER.',
    ],
    'the image is missing' => [
        ['inspect' => fn () => Process::result('', 'Error response from daemon: No such image: molly-verifier:local', 1)],
        'SANDBOX_CONTAINER_IMAGE_MISSING: Docker has no image molly-verifier:local. Molly never pulls or builds one. Build it from the Dockerfile that ships with Molly: docker build --tag molly-verifier:local '.dirname(__DIR__, 2).'/docker/verifier',
    ],
]);

it('runs check-container.php once through the run it is given, in a directory of its own below storage/molly, and removes it', function () {
    answerDockerClient($this);
    $calls = [];

    $problem = $this->docker->problem('molly-verifier:local', $this->workspace, function (...$arguments) use (&$calls) {
        $calls[] = [...$arguments, 'mode' => fileperms($arguments[3]) & 0777];

        return containerResult(0);
    });

    expect($problem)->toBeNull()
        ->and($calls)->toHaveCount(1)
        ->and(array_slice($calls[0], 0, 3))->toBe([$this->workspace, [], [PHP_BINARY, dirname(__DIR__, 2).'/src/Execution/check-container.php', $this->workspace]])
        ->and($calls[0][3])->toMatch('#^'.preg_quote(storage_path('molly/container-check-'), '#').'[0-9a-f]{16}$#')
        ->and($calls[0][4])->toBe(60)
        ->and($calls[0]['mode'])->toBe(0700)
        ->and(is_dir($calls[0][3]))->toBeFalse()
        ->and(array_column($this->processes, 'verb'))->toBe(['version', 'inspect']);
});

it('names the image unfit with the lines of what PHP printed on either stream', function (array $result, string $words) {
    answerDockerClient($this);

    $problem = $this->docker->problem('molly-verifier:local', $this->workspace, fn () => $result);

    expect($problem)->toBe('SANDBOX_CONTAINER_UNFIT: The image molly-verifier:local cannot hold a run of this workspace: '.$words.' The image needs PHP with FFI, a PHP version that vendor/composer/platform_check.php accepts, and a Linux kernel with Landlock. Build it with the PHP version of the workspace, for example: docker build --build-arg PHP=8.4 --tag molly-verifier:local '.dirname(__DIR__, 2).'/docker/verifier')
        ->and(glob(storage_path('molly/container-check-*')))->toBe([]);
})->with([
    'on standard error' => [['exit_code' => 255, 'output' => '', 'error' => "PHP Fatal error:  Uncaught RuntimeException: SANDBOX_UNAVAILABLE: Landlock is not available on this host.\nmore", 'timed_out' => false, 'isolation' => 'container'], 'PHP Fatal error:  Uncaught RuntimeException: SANDBOX_UNAVAILABLE: Landlock is not available on this host. more'],
    'on standard output only' => [['exit_code' => 255, 'output' => "Fatal error: Composer detected issues in your platform.\nmore", 'error' => '', 'timed_out' => false, 'isolation' => 'container'], 'Fatal error: Composer detected issues in your platform. more'],
    'a header and the reason Composer gives' => [['exit_code' => 255, 'output' => "Composer detected issues in your platform:\n\n- Your Composer dependencies require a PHP version \">= 8.4.0\". You are running 8.3.6.\n", 'error' => '', 'timed_out' => false, 'isolation' => 'container'], 'Composer detected issues in your platform: - Your Composer dependencies require a PHP version ">= 8.4.0". You are running 8.3.6.'],
    'on neither' => [['exit_code' => 1, 'output' => '', 'error' => '', 'timed_out' => false, 'isolation' => 'container'], 'no message'],
]);

it('bounds the reason of an unfit image to 600 bytes', function () {
    answerDockerClient($this);

    $problem = $this->docker->problem('molly-verifier:local', $this->workspace, fn () => ['exit_code' => 255, 'output' => str_repeat('x', 1000), 'error' => '', 'timed_out' => false, 'isolation' => 'container']);

    expect($problem)->toStartWith('SANDBOX_CONTAINER_UNFIT: The image molly-verifier:local cannot hold a run of this workspace: '.str_repeat('x', 600).' The image needs')
        ->and(mb_check_encoding($problem, 'UTF-8'))->toBeTrue();
});

it('gives the message of a trial run that was refused, and removes its directory', function () {
    answerDockerClient($this);

    $problem = $this->docker->problem('molly-verifier:local', $this->workspace, fn () => throw new RuntimeException('SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (x).'));

    expect($problem)->toBe('SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (x).')
        ->and(glob(storage_path('molly/container-check-*')))->toBe([]);
});

it('ends the container of a command that ran out of time, and gives its result back', function () {
    answerDockerClient($this);
    $result = containerResult(124, 'late', true);

    expect($this->docker->finish($result, $this->evidence.'/pest-a1'))->toBe($result)
        ->and($this->processes)->toBe([['verb' => 'rm', 'command' => ['docker', 'rm', '--force', Container::name($this->evidence.'/pest-a1')], 'path' => '/']]);
});

it('gives back the result of a command that Docker started, and asks Docker nothing', function (int $exitCode) {
    answerDockerClient($this);
    $result = containerResult($exitCode, 'own words');

    expect($this->docker->finish($result, $this->evidence.'/pest-a1'))->toBe($result)
        ->and($this->processes)->toBe([]);
})->with([0, 1, 124, 126, 255]);

it('refuses with the words of Docker when Docker started no container', function (string $error, string $message) {
    answerDockerClient($this);

    expect(fn () => $this->docker->finish(containerResult(125, $error), $this->evidence.'/pest-a1'))
        ->toThrow(RuntimeException::class, $message);
    expect($this->processes)->toBe([]);
})->with([
    'a folder that Docker cannot see' => [
        "docker: Error response from daemon: bind source path does not exist: /var/folders/x\n\nRun 'docker run --help' for more information",
        'SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (docker: Error response from daemon: bind source path does not exist: /var/folders/x). Docker sees only the folders that it shares with its virtual machine; share the workspace and the storage folder of the application.',
    ],
    'a folder that is not shared' => [
        'docker: Error response from daemon: Mounts denied: The path /Users/ada/x is not shared from the host and is not known to Docker.',
        'SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (docker: Error response from daemon: Mounts denied: The path /Users/ada/x is not shared from the host and is not known to Docker.). Docker sees only the folders that it shares with its virtual machine; share the workspace and the storage folder of the application.',
    ],
    'no words' => ['', 'SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (no message).'],
]);

it('says that two mount paths resolve to one folder for a duplicate mount point, and does not ask to share folders', function () {
    answerDockerClient($this);

    try {
        $this->docker->finish(containerResult(125, "docker: Error response from daemon: Duplicate mount point: /x/workspace\n\nRun 'docker run --help' for more information"), $this->evidence.'/pest-a1');
        $message = '';
    } catch (RuntimeException $exception) {
        $message = $exception->getMessage();
    }

    expect($message)->toBe('SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (docker: Error response from daemon: Duplicate mount point: /x/workspace). Two mount paths of the command resolve to the same folder.')
        ->and($message)->not->toContain('shares')
        ->and($message)->not->toContain('share the workspace')
        ->and($this->processes)->toBe([]);
});

it('does not ask to share folders for a reason that is not about a folder Docker cannot see', function () {
    answerDockerClient($this);

    expect(fn () => $this->docker->finish(containerResult(125, 'docker: Error response from daemon: invalid mount config for type "bind"'), $this->evidence.'/pest-a1'))
        ->toThrow(RuntimeException::class, 'SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (docker: Error response from daemon: invalid mount config for type "bind").');
});

it('keeps the words of Docker valid UTF-8 and cuts them at 300 bytes', function () {
    try {
        $this->docker->finish(containerResult(125, "docker: Error \xff response: ".str_repeat('é', 200)."\nsecond line"), $this->evidence.'/pest-a1');
        $message = '';
    } catch (RuntimeException $exception) {
        $message = $exception->getMessage();
    }
    $words = Str::between($message, 'Docker did not start the container (', ').');

    expect(mb_check_encoding($message, 'UTF-8'))->toBeTrue()
        ->and($words)->toStartWith('docker: Error ? response: éé')
        ->and(strlen($words))->toBeLessThanOrEqual(300)
        ->and(strlen($words))->toBeGreaterThan(297)
        ->and($message)->not->toContain('second line');
});

it('ends the containers of the evidence directories in a directory with one command', function () {
    answerDockerClient($this);

    $this->docker->endContainersIn($this->evidence);

    expect($this->processes)->toBe([['verb' => 'rm', 'command' => ['docker', 'rm', '--force', Container::name($this->evidence.'/pest-a1'), Container::name($this->evidence.'/pest-b2')], 'path' => '/']]);
});

it('asks Docker nothing when no evidence directory lies in the directory', function (string $directory) {
    File::ensureDirectoryExists($this->root.'/empty');
    File::put($this->root.'/empty/report.json', '{}');
    answerDockerClient($this);

    $this->docker->endContainersIn($this->root.'/'.$directory);

    expect($this->processes)->toBe([]);
})->with(['a directory that is not there' => 'missing', 'a directory without directories in it' => 'empty']);

it('lets an end that Docker refuses pass without an error', function () {
    answerDockerClient($this, ['rm' => fn () => Process::result('', 'Cannot connect to the Docker daemon', 1)]);

    $this->docker->endContainersIn($this->evidence);

    expect($this->processes)->toHaveCount(1);
});

it('never runs a docker program of the working directory, whatever PATH says', function () {
    // A docker of the workspace, and PATH entries relative to the working directory of Molly that would find it first.
    File::ensureDirectoryExists($this->workspace.'/vendor/bin');
    File::ensureDirectoryExists($this->root.'/bin');
    foreach ([$this->workspace.'/docker', $this->workspace.'/vendor/bin/docker'] as $planted) {
        File::put($planted, "#!/bin/sh\necho planted >> '".$this->root."/planted.log'\n");
        chmod($planted, 0755);
    }
    File::put($this->root.'/bin/docker', "#!/bin/sh\necho \"\$*\" >> '".$this->root."/docker.log'\n");
    chmod($this->root.'/bin/docker', 0755);
    inDirectoryWithPath($this->workspace, '.:./vendor/bin:'.$this->root.'/bin:'.getenv('PATH'), function () {
        $this->docker->problem('molly-verifier:local', $this->workspace, null);
        $this->docker->endContainersIn($this->evidence);
    });

    expect(File::exists($this->root.'/planted.log'))->toBeFalse()
        ->and(file($this->root.'/docker.log', FILE_IGNORE_NEW_LINES))->toBe([
            'version --format {{.Server.Version}}',
            'image inspect --format {{.Id}} molly-verifier:local',
            'rm --force '.Container::name($this->evidence.'/pest-a1').' '.Container::name($this->evidence.'/pest-b2'),
        ]);
});
