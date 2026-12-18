<?php

namespace Sifrious\Molly\Actions;

use RuntimeException;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Workspace;
use Sifrious\Molly\Workspace\Directory;

/**
 * One digest for what an approval covers: the files that the task may change and its Pest test.
 */
class DigestTaskFiles
{
    /**
     * The digest of the files the task may change and its Pest test, as they are now.
     *
     * Refuses when the workspace is gone, a path leads through a symbolic link, or a file cannot be read.
     */
    public function handle(Task $task): string
    {
        $workspace = new Workspace($task->workspace);

        $hashes = [];
        foreach (array_merge([$task->test_path], $task->paths) as $path) {
            $hashes[$path] = $this->hash($workspace->resolve($path), $path);
        }

        return self::of($hashes);
    }

    /**
     * @param  array<string, string|null>  $hashes  the SHA-256 of each file by its path, null for a file that is missing
     */
    public static function of(array $hashes): string
    {
        ksort($hashes, SORT_STRING);

        $text = '';
        foreach ($hashes as $path => $hash) {
            $text .= $path."\0".($hash ?? 'missing')."\n";
        }

        return hash('sha256', $text);
    }

    private function hash(string $file, string $path): ?string
    {
        if (! file_exists($file)) {
            return null;
        }

        [$hash, $reason] = Directory::attempt(fn (): string|false => hash_file('sha256', $file));

        if ($hash === false) {
            throw new RuntimeException('FILE_UNREADABLE: Molly could not read '.$path.' ('.$reason.'). Make it readable by this user.');
        }

        return $hash;
    }
}
