<?php

namespace Sifrious\Molly\Screens;

use RuntimeException;
use Sifrious\Molly\Workspace\GitBinary;
use Symfony\Component\Process\Process;

final class ScreenSource
{
    /** @return array{branch: ?string, commit: ?string, dirty: bool, sha256: string} */
    public function observe(string $root): array
    {
        $commit = trim($this->git($root, ['rev-parse', '--verify', '--quiet', 'HEAD'], allowFailure: true));
        $tracked = $commit === '' ? '' : $this->git($root, ['diff', '--binary', '--no-ext-diff', '--no-textconv', 'HEAD', '--', '.']);
        $untracked = array_filter(explode("\0", $this->git($root, ['ls-files', '-z', '--others', '--exclude-standard', '--', '.'])), fn (string $path): bool => $path !== '' && ! str_starts_with($path, '.molly/'));
        sort($untracked);
        $digests = array_map(fn (string $path): string => $path."\0".(is_file($root.'/'.$path) ? hash_file('sha256', $root.'/'.$path) : 'not-a-file'), $untracked);

        $branch = trim($this->git($root, ['symbolic-ref', '--quiet', '--short', 'HEAD'], allowFailure: true));

        return [
            'branch' => $branch === '' ? null : $branch,
            'commit' => $commit === '' ? null : $commit,
            'dirty' => $tracked !== '' || $untracked !== [],
            'sha256' => hash('sha256', implode("\n", [$commit, hash('sha256', $tracked), ...$digests, $this->builtAssets($root)])),
        ];
    }

    /**
     * The Git blob hash of each file as it is on disk now, so an uncommitted change has its own hash.
     *
     * @param  list<string>  $paths
     * @return array<string, string>
     */
    public function blobs(string $root, array $paths): array
    {
        $paths = array_values(array_filter($paths, fn (string $path): bool => is_file($root.'/'.$path) && ! str_contains($path, "\n")));
        if ($paths === []) {
            return [];
        }
        $hashes = explode("\n", trim($this->git($root, ['hash-object', '--stdin-paths'], input: implode("\n", $paths)."\n")));

        return array_combine($paths, $hashes);
    }

    private function builtAssets(string $root): string
    {
        $manifest = $root.'/public/build/manifest.json';

        return is_file($manifest) ? (string) hash_file('sha256', $manifest) : 'no-built-assets';
    }

    /** @param  list<string>  $arguments */
    private function git(string $root, array $arguments, bool $allowFailure = false, ?string $input = null): string
    {
        $process = new Process([GitBinary::require(), '-C', $root, ...$arguments], input: $input, timeout: 60);
        $process->run();
        $process->isSuccessful() || $allowFailure || throw new RuntimeException('SCREEN_SOURCE_UNREADABLE: git '.$arguments[0].' failed in '.$root.'. '.trim($process->getErrorOutput()));

        return $process->getOutput();
    }
}
