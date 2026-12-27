<?php

namespace Sifrious\Molly\Screens;

use Illuminate\Support\Facades\File;
use RuntimeException;
use Sifrious\Molly\Settings\MollyHome;
use Sifrious\Molly\Workspace\Directory;
use Symfony\Component\Process\ExecutableFinder;
use Symfony\Component\Process\Process;

final class ScreenRunner
{
    public function installed(): bool
    {
        return is_file($this->directory().'/ready');
    }

    public function install(?callable $output = null): string
    {
        $directory = $this->directory();
        Directory::ensure($directory);
        foreach (['package.json', 'package-lock.json'] as $file) {
            File::copy($this->source().'/'.$file, $directory.'/'.$file);
        }
        $this->mustRun([$this->executable('npm'), 'ci', '--ignore-scripts', '--no-audit', '--no-fund'], $output);
        $this->mustRun([$this->executable('node'), 'node_modules/playwright/cli.js', 'install', 'chromium-headless-shell'], $output);
        File::put($directory.'/ready', $this->lockSha256());

        return $directory;
    }

    public function requireInstalled(): void
    {
        $this->installed() || throw new RuntimeException('SCREEN_RUNNER_MISSING: The browser runner is not installed. Run php artisan molly:screens-install. It installs Playwright '.$this->playwright().' under '.$this->directory().'.');
    }

    public function start(string $job): Process
    {
        $script = $this->directory().'/capture-'.substr($this->sha256(), 0, 16).'.mjs';
        is_file($script) || Directory::replaceFile($script, (string) file_get_contents($this->source().'/capture.mjs'), 'SCREEN_RUNNER_UNWRITABLE');
        $process = new Process([$this->executable('node'), $script, $job], $this->directory(), $this->browsers(), timeout: null);
        $process->start();

        return $process;
    }

    public function playwright(): string
    {
        return (string) json_decode((string) file_get_contents($this->source().'/package.json'), true)['dependencies']['playwright'];
    }

    public function sha256(): string
    {
        $files = array_map(fn (string $file): string => (string) hash_file('sha256', $file), [
            $this->source().'/capture.mjs', $this->source().'/package-lock.json', dirname($this->source()).'/probe.php',
        ]);

        return hash('sha256', implode("\n", $files));
    }

    private function lockSha256(): string
    {
        return (string) hash_file('sha256', $this->source().'/package-lock.json');
    }

    private function directory(): string
    {
        return MollyHome::path().'/screen-runner/'.substr($this->lockSha256(), 0, 16);
    }

    /** @return array<string, string> */
    private function browsers(): array
    {
        return ['PLAYWRIGHT_BROWSERS_PATH' => MollyHome::path().'/screen-runner/browsers'];
    }

    private function source(): string
    {
        return dirname(__DIR__, 2).'/resources/screens/runner';
    }

    private function executable(string $name): string
    {
        return (new ExecutableFinder)->find($name) ?? throw new RuntimeException('NODE_MISSING: '.$name.' is not on PATH. Molly needs Node 20 or later to take screenshots.');
    }

    /** @param  list<string>  $command */
    private function mustRun(array $command, ?callable $output): void
    {
        $process = new Process($command, $this->directory(), $this->browsers(), timeout: 900);
        $process->run($output === null ? null : fn (string $type, string $text) => $output($text));
        $process->isSuccessful() || throw new RuntimeException('SCREEN_RUNNER_INSTALL_FAILED: '.basename($command[0]).' exited '.$process->getExitCode().'. '.mb_substr(trim($process->getErrorOutput() ?: $process->getOutput()), 0, 1500));
    }
}
