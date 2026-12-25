<?php

namespace Sifrious\Molly\Execution;

use Closure;
use Illuminate\Contracts\Process\ProcessResult;
use Illuminate\Process\Exceptions\ProcessTimedOutException;
use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use RuntimeException;
use Sifrious\Molly\Workspace\Directory;

/** The Docker client of the sandbox: what Molly asks Docker, and how it ends the containers it started. */
final class Docker
{
    /** A container ends itself this many seconds after Molly stops waiting for it. */
    public const CONTAINER_GRACE = 5;

    /** `docker run` exits with it when Docker failed and the command did not start. */
    private const EXIT_CODE_DOCKER_FAILED = 125;

    /** Docker's reasons for a folder it cannot see: the folder is not shared, or the host path is missing. */
    private const SHARING_REASON = '/mounts? denied|not shared|bind source path does not exist/i';

    /**
     * A pending `docker` process with the given timeout, run from the root
     * directory. A relative entry of PATH then never finds a `docker` of the
     * workspace.
     */
    public function client(int $timeout): PendingProcess
    {
        return Process::timeout($timeout)->path('/');
    }

    /**
     * Why the container of the image would not start or not hold, or null.
     *
     * Molly asks Docker, then runs check-container.php in the sandbox, in a
     * directory of its own below storage/molly. With $run null no container
     * starts, and the answer is null once Docker has the image.
     *
     * @param  Closure(string, list<string>, list<string>, string, int): array{exit_code: int, output: string, error: string, timed_out: bool, isolation: string}|null  $run
     */
    public function problem(string $image, string $workspace, ?Closure $run): ?string
    {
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

        if ($run === null) {
            return null;
        }

        $directory = storage_path('molly/container-check-'.bin2hex(random_bytes(8)));
        Directory::ensure($directory, 0700);

        try {
            $result = $run($workspace, [], [PHP_BINARY, __DIR__.'/check-container.php', $workspace], $directory, 60);
        } catch (RuntimeException $exception) {
            return $exception->getMessage();
        } finally {
            File::deleteDirectory($directory);
        }

        if ($result['exit_code'] === 0) {
            return null;
        }

        return 'SANDBOX_CONTAINER_UNFIT: The image '.$image.' cannot hold a run of this workspace: '.$this->reason($result['error']."\n".$result['output']).' The image needs PHP with FFI, a PHP version that vendor/composer/platform_check.php accepts, and a Linux kernel with Landlock. Build it with the PHP version of the workspace, for example: docker build --build-arg PHP=8.4 --tag '.$image.' '.$root.'/docker/verifier';
    }

    /**
     * What the end of a run does for a command that ran in a container: after a
     * timeout it ends the container of the evidence directory; with exit code 125
     * it throws. Otherwise it gives the result back unchanged and asks Docker
     * nothing.
     *
     * @param  array{exit_code: int, output: string, error: string, timed_out: bool, isolation: string}  $result
     * @return array{exit_code: int, output: string, error: string, timed_out: bool, isolation: string}
     */
    public function finish(array $result, string $evidenceDirectory): array
    {
        if ($result['timed_out']) {
            $this->endContainers([$evidenceDirectory]);
        } elseif ($result['exit_code'] === self::EXIT_CODE_DOCKER_FAILED) {
            $reason = $this->firstLine($result['error']);
            $message = 'SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container ('.$reason.').';

            if (preg_match(self::SHARING_REASON, $reason) === 1) {
                $message .= ' Docker sees only the folders that it shares with its virtual machine; share the workspace and the storage folder of the application.';
            } elseif (str_contains($reason, 'Duplicate mount point')) {
                $message .= ' Two mount paths of the command resolve to the same folder.';
            }

            throw new RuntimeException($message);
        }

        return $result;
    }

    /**
     * End the containers of the commands whose evidence directories lie directly
     * in the given directory. A killed Docker client leaves its container running.
     */
    public function endContainersIn(string $directory): void
    {
        if (! is_dir($directory)) {
            return;
        }

        $directories = [];
        foreach (scandir($directory) as $entry) {
            if ($entry === '.' || $entry === '..') {
                continue;
            }
            $path = $directory.'/'.$entry;
            // The inference accounting keeps its records in a directory of its own here.
            // No container is named after it.
            if ($entry !== 'inference' && is_dir($path)) {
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
            return $this->client(30)->run(['docker', ...$arguments]);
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

    /**
     * Every non-empty line of the text, trimmed and joined with spaces, at most
     * 600 bytes without breaking a UTF-8 character, or `no message` when nothing
     * is left. Keeps the header and the reason that Composer prints on the next
     * line. A byte that is not UTF-8 becomes a question mark.
     */
    private function reason(string $text): string
    {
        $lines = array_filter(array_map(trim(...), explode("\n", mb_scrub($text, 'UTF-8'))), fn (string $line): bool => $line !== '');
        $reason = implode(' ', $lines);

        return $reason === '' ? 'no message' : mb_strcut($reason, 0, 600, 'UTF-8');
    }
}
