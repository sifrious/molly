<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Screens\ScreenRunner;
use Throwable;

use function Laravel\Prompts\note;

final class MollyScreensInstallCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:screens-install {--json : Print JSON only}';

    protected $description = 'Install the pinned browser Molly uses to photograph screens';

    public function handle(ScreenRunner $runner): int
    {
        try {
            $json = (bool) $this->option('json');
            $json || note('Installing Playwright '.$runner->playwright().' and its Chromium. This downloads about 100 MB unless it is already cached.');
            $directory = $runner->install($json ? null : fn (string $text) => $this->output->write($text));
            $json ? $this->writeJson(['status' => 'installed', 'directory' => $directory, 'playwright' => $runner->playwright()]) : note('Ready in '.$directory.'. Run php artisan molly:screens.');

            return self::SUCCESS;
        } catch (Throwable $exception) {
            return $this->reportException($exception);
        }
    }
}
