<?php

namespace Sifrious\Molly\Execution;

use Illuminate\Contracts\Process\ProcessResult;
use Illuminate\Process\Exceptions\ProcessTimedOutException;
use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use RuntimeException;
use Sifrious\Molly\Workspace\Directory;

final class Sandbox
{
    /** @var list<string> */
    public const HOST_READ_PATHS = ['/usr', '/bin', '/lib', '/lib64', '/etc', '/dev', '/proc'];

    /** @var list<string> */
    /**
     * The only inherited variables a child process receives. PHPRC and
     * PHP_INI_SCAN_DIR keep the child on the same php.ini and extensions.
     */
    public const ENV_ALLOWLIST = ['PATH', 'HOME', 'USER', 'LOGNAME', 'LANG', 'LC_ALL', 'LC_CTYPE', 'TZ', 'TERM', 'PWD', 'TMPDIR', 'PHPRC', 'PHP_INI_SCAN_DIR'];

    /** A container ends itself this many seconds after Molly stops waiting for it. */
    private const CONTAINER_GRACE = 5;

    /** `docker run` exits with it when Docker failed and the command did not start. */
    private const EXIT_CODE_DOCKER_FAILED = 125;

    private ?bool $available = null;

    public function available(): bool
    {
        if ($this->available !== null) {
            return $this->available;
        }

        if (Landlock::abi() === null
            || ! function_exists('pcntl_unshare')
            || ! function_exists('proc_open')
            || ! defined('CLONE_NEWUSER')
            || ! defined('CLONE_NEWNET')) {
            return $this->available = false;
        }

        try {
            $process = proc_open(
                [PHP_BINARY, '-r', 'exit(@pcntl_unshare(CLONE_NEWUSER | CLONE_NEWNET) ? 0 : 1);'],
                [
                    0 => ['file', '/dev/null', 'r'],
                    1 => ['file', '/dev/null', 'w'],
                    2 => ['file', '/dev/null', 'w'],
                ],
                $pipes,
            );
        } catch (\Throwable) {
            return $this->available = false;
        }

        if (! is_resource($process)) {
            return $this->available = false;
        }

        return $this->available = proc_close($process) === 0;
    }

    public function allowUnsafe(): bool
    {
        return (bool) config('molly.sandbox.allow_unsafe', false);
    }

    /** The image of the container for the writer and Pest. Only the configuration of the application names it. */
    public function image(): string
    {
        return trim((string) config('molly.sandbox.container', ''));
    }

    /** What holds back the code of a run. Throws SANDBOX_UNAVAILABLE when nothing does and nobody allowed that. */
    public function isolation(): Isolation
    {
        return Isolation::choose($this->image(), $this->available(), $this->allowUnsafe());
    }

    /**
     * Refuse the safe workflow before a run is saved when nothing would isolate
     * it, or, for a container, when the container would not start or not hold.
     */
    public function refuseSafeWorkflow(string $workspace): void
    {
        $this->isolation();

        if ($this->image() !== '') {
            $problem = $this->containerProblem($workspace);

            if ($problem !== null) {
                throw new RuntimeException($problem);
            }
        }
    }

    /**
     * Why the container of a run would not start or not hold, or null.
     *
     * Molly asks Docker, then runs check-container.php in the sandbox, in a
     * directory of its own below storage/molly. With $start false no container
     * starts, and the answer is null once Docker has the image.
     */
    public function containerProblem(string $workspace, bool $start = true): ?string
    {
        $image = $this->image();
        $root = dirname(__DIR__, 2);

        $version = $this->docker(['version', '--format', '{{.Server.Version}}']);
        if ($version === null) {
            return 'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer. Start Docker, or clear MOLLY_SANDBOX_CONTAINER.';
        }
        if ($version->exitCode() !== 0) {
            return 'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer ('.$this->firstLine($version->errorOutput()).'). Start Docker, or clear MOLLY_SANDBOX_CONTAINER.';
        }

        $inspect = $this->docker(['image', 'inspect', '--format', '{{.Id}}', $image]);
        if ($inspect === null || $inspect->exitCode() !== 0) {
            return 'SANDBOX_CONTAINER_IMAGE_MISSING: Docker has no image '.$image.'. Molly never pulls or builds one. Build it from the Dockerfile that ships with Molly: docker build --tag '.$image.' '.$root.'/docker/verifier';
        }

        if (! $start) {
            return null;
        }

        $directory = storage_path('molly/container-check-'.bin2hex(random_bytes(8)));
        Directory::ensure($directory, 0700);

        $result = null;
        $problem = null;
        try {
            $result = $this->run($workspace, [], [PHP_BINARY, __DIR__.'/check-container.php', $workspace], $directory, 60);
        } catch (RuntimeException $exception) {
            $problem = $exception->getMessage();
        } finally {
            File::deleteDirectory($directory);
        }

        if ($problem !== null) {
            return $problem;
        }

        if ($result === null || $result['exit_code'] === 0) {
            return null;
        }

        return 'SANDBOX_CONTAINER_UNFIT: The image '.$image.' cannot hold a run of this workspace: '.$this->firstLine($result['error']).$result['output'].' The image needs PHP with FFI, a PHP version that vendor/composer/platform_check.php accepts, and a Linux kernel with Landlock. Build it with the PHP version of the workspace, for example: docker build --build-arg PHP=8.4 --tag '.$image.' '.$root.'/docker/verifier';
    }

    /**
     * @param  list<string>  $writablePaths
     * @param  list<string>  $command
     * @param  array<string, string|false>  $env
     * @return array{exit_code: int, output: string, error: string, timed_out: bool, isolation: string}
     */
    public function run(string $workspace, array $writablePaths, array $command, string $evidenceDirectory, int $timeout, array $env = []): array
    {
        $isolation = $this->isolation();
        $timeout = max(1, min(3600, $timeout));
        $process = Process::timeout($timeout)->path($workspace);

        if ($isolation === Isolation::None) {
            return $this->start($isolation, $process->env($this->childEnvironment($env, sys_get_temp_dir(), $workspace)), $command);
        }

        $tmp = $evidenceDirectory.'/sandbox-tmp';
        if (! is_dir($tmp) && ! mkdir($tmp, 0700, true) && ! is_dir($tmp)) {
            throw new RuntimeException('SANDBOX_UNAVAILABLE: Molly could not create the sandbox temp directory.');
        }

        $read = $this->readPaths($workspace);
        if ($isolation === Isolation::Landlock) {
            $read = array_values(array_unique(array_merge($read, $this->hostPaths($command))));
        }

        $policy = [
            'workspace' => $workspace,
            'writable' => $this->writablePaths($workspace, $writablePaths),
            'read' => $read,
            'evidence' => $evidenceDirectory,
            'tmp' => $tmp,
            'command' => $command,
            'env' => $env,
        ];
        $policyPath = $evidenceDirectory.'/sandbox-policy-'.bin2hex(random_bytes(8)).'.json';

        if ($isolation === Isolation::Container) {
            // Docker runs in the workspace with Molly's environment (it needs DOCKER_HOST); nothing of it reaches the container, and run-sandboxed.php gets the child environment.
            $container = Container::run(
                $this->image(),
                $policy,
                $policyPath,
                $this->childEnvironment($env, $tmp, $workspace),
                posix_geteuid(),
                posix_getegid(),
                $timeout + self::CONTAINER_GRACE,
            );
            $policy = $container['policy'];
            $command = $container['command'];
        } else {
            $process = $process->env($this->childEnvironment($env, $tmp, $workspace));
            $command = [PHP_BINARY, '-d', 'ffi.enable=1', __DIR__.'/run-sandboxed.php', $policyPath];
        }

        file_put_contents($policyPath, json_encode($policy, JSON_THROW_ON_ERROR));

        try {
            $result = $this->start($isolation, $process, $command);
        } finally {
            @unlink($policyPath);
        }

        if ($isolation === Isolation::Container && $result['timed_out']) {
            $this->endContainers([$evidenceDirectory]);
        } elseif ($isolation === Isolation::Container && $result['exit_code'] === self::EXIT_CODE_DOCKER_FAILED) {
            throw new RuntimeException('SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container ('.$this->firstLine($result['error']).'). Docker sees only the folders that it shares with its virtual machine; share the workspace and the storage folder of the application.');
        }

        return $result;
    }

    /**
     * Build the whole environment of a child process: the allowlisted
     * variables, then the caller's own. Every other inherited variable is
     * removed, because Symfony Process passes on anything left unset here.
     *
     * @param  array<string, string|false>  $env
     * @return array<string, string|false>
     */
    public function childEnvironment(array $env, string $tmp, string $workspace): array
    {
        $child = [];
        foreach (self::ENV_ALLOWLIST as $key) {
            $value = getenv($key);
            if ($value !== false) {
                $child[$key] = $value;
            }
        }
        foreach ($env as $key => $value) {
            $child[$key] = $value;
        }
        $child['TMPDIR'] = $tmp;
        $child['PWD'] = $workspace;
        foreach (array_keys(getenv() + $_ENV + $_SERVER) as $key) {
            if (is_string($key) && ! array_key_exists($key, $child)) {
                $child[$key] = false;
            }
        }

        return $child;
    }

    /**
     * @return list<string>
     */
    private function readPaths(string $workspace): array
    {
        $paths = [$workspace, __DIR__, $workspace.'/vendor'];

        // Pest resolves its project root from the real autoloader path
        // (dirname(vendor/autoload.php, 2)), so the project that really owns
        // the vendor directory must be readable. For a normal workspace that
        // is the workspace itself; it only differs when vendor is a symlink.
        $vendorReal = realpath($workspace.'/vendor');
        if ($vendorReal !== false) {
            $paths[] = dirname($vendorReal);
        }

        return $this->realPaths($paths);
    }

    /**
     * @param  list<string>  $command
     * @return list<string>
     */
    private function hostPaths(array $command): array
    {
        $paths = [dirname(PHP_BINARY)];
        foreach ([$command[0] ?? null, $command[1] ?? null] as $path) {
            if (is_string($path) && $path !== '') {
                $paths[] = $path;
            }
        }

        return $this->realPaths($paths);
    }

    /**
     * @param  list<string>  $paths
     * @return list<string>
     */
    private function realPaths(array $paths): array
    {
        $resolved = [];
        foreach ($paths as $path) {
            $real = realpath($path);
            if ($real !== false) {
                $resolved[] = $real;
            }
        }

        return array_values(array_unique($resolved));
    }

    /**
     * @param  list<string>  $paths
     * @return list<string>
     */
    private function writablePaths(string $workspace, array $paths): array
    {
        $result = [];
        foreach ($paths as $path) {
            if ($path === '') {
                continue;
            }
            $absolute = str_starts_with($path, '/') ? $path : $workspace.'/'.$path;
            if (is_file($absolute) || is_dir($absolute)) {
                $result[] = $absolute;
            }
        }

        return $result;
    }

    /**
     * @param  list<array{path: string, content: string}>  $edits
     * @param  list<string>  $writablePaths
     */
    public function apply(string $workspace, array $edits, array $writablePaths, string $evidenceDirectory): void
    {
        if ($this->isolation() === Isolation::None) {
            throw new RuntimeException('SANDBOX_UNAVAILABLE: Molly cannot isolate the writer and Pest verifier on this host.');
        }

        $editsPath = $evidenceDirectory.'/proposal-'.bin2hex(random_bytes(8)).'.json';
        file_put_contents($editsPath, json_encode($edits, JSON_THROW_ON_ERROR));
        foreach ($edits as $edit) {
            $absolute = $workspace.'/'.$edit['path'];
            if (! is_dir(dirname($absolute)) && ! mkdir(dirname($absolute), 0777, true) && ! is_dir(dirname($absolute))) {
                throw new RuntimeException('WORKSPACE_WRITE_FAILED: Molly could not apply the proposal.');
            }
            if (! file_exists($absolute) && file_put_contents($absolute, '') === false) {
                throw new RuntimeException('WORKSPACE_WRITE_FAILED: Molly could not apply the proposal.');
            }
        }

        try {
            $result = $this->run(
                $workspace,
                $writablePaths,
                [PHP_BINARY, __DIR__.'/apply-files.php', $editsPath, $workspace],
                $evidenceDirectory,
                30,
            );
            if ($result['timed_out'] || $result['exit_code'] !== 0) {
                throw new RuntimeException('WORKSPACE_WRITE_FAILED: Molly could not apply the proposal inside the sandbox.');
            }
        } finally {
            @unlink($editsPath);
        }
    }

    /**
     * @param  list<string>  $command
     * @return array{exit_code: int, output: string, error: string, timed_out: bool, isolation: string}
     */
    private function start(Isolation $isolation, PendingProcess $process, array $command): array
    {
        try {
            $result = $process->run($command);

            return [
                'exit_code' => $result->exitCode() ?? 1,
                'output' => $result->output(),
                'error' => $result->errorOutput(),
                'timed_out' => false,
                'isolation' => $isolation->value,
            ];
        } catch (ProcessTimedOutException $exception) {
            return [
                'exit_code' => 124,
                'output' => $exception->result->output(),
                'error' => $exception->result->errorOutput(),
                'timed_out' => true,
                'isolation' => $isolation->value,
            ];
        }
    }

    /**
     * End the containers of the commands whose evidence directories lie directly
     * in the given directory. A killed Docker client leaves its container running.
     */
    public function endContainersIn(string $directory): void
    {
        if ($this->image() === '' || ! is_dir($directory)) {
            return;
        }

        $directories = [];
        foreach (scandir($directory) as $entry) {
            if ($entry === '.' || $entry === '..') {
                continue;
            }
            $path = $directory.'/'.$entry;
            if (is_dir($path)) {
                $directories[] = $path;
            }
        }

        $this->endContainers($directories);
    }

    /**
     * Run one `docker rm --force` that names the containers of all the given
     * evidence directories. Does nothing for an empty list.
     *
     * @param  list<string>  $evidenceDirectories
     */
    private function endContainers(array $evidenceDirectories): void
    {
        if ($evidenceDirectories === []) {
            return;
        }

        $arguments = ['rm', '--force'];
        foreach ($evidenceDirectories as $evidenceDirectory) {
            $arguments[] = Container::name($evidenceDirectory);
        }

        $this->docker($arguments);
    }

    /**
     * Run `docker` with the given arguments through Laravel's Process facade,
     * limited to 30 seconds. Returns null when Docker does not answer in time.
     *
     * @param  list<string>  $arguments
     */
    private function docker(array $arguments): ?ProcessResult
    {
        try {
            return Process::timeout(30)->run(['docker', ...$arguments]);
        } catch (ProcessTimedOutException) {
            return null;
        }
    }

    /**
     * The first line of the text, trimmed, at most 300 bytes without breaking
     * a UTF-8 character, or `no message` when nothing is left. A byte that is
     * not UTF-8 becomes a question mark, so the message stays valid UTF-8.
     */
    private function firstLine(string $text): string
    {
        $line = trim((string) strtok(trim(mb_scrub($text, 'UTF-8')), "\n"));

        return $line === '' ? 'no message' : mb_strcut($line, 0, 300, 'UTF-8');
    }
}
