<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Actions\CaptureScreens;
use Throwable;

use function Laravel\Prompts\note;
use function Laravel\Prompts\table;

final class MollyScreensCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:screens
        {--workspace= : Laravel project root (default: current app)}
        {--state=* : Visit only this state from molly-screens.json}
        {--viewport=* : Visit only this viewport}
        {--repeat : Photograph every page twice and record whether the images match}
        {--fresh : Capture again even when nothing changed}
        {--list : List routes and views without opening a browser}
        {--workers=4 : Browsers to run at once}
        {--port=47100 : First local port to serve the app on}
        {--json : Print JSON only}';

    protected $description = 'Photograph every screen of a Laravel app from its seeded states and index the result';

    public function handle(CaptureScreens $capture): int
    {
        try {
            $json = (bool) $this->option('json');
            $result = $capture->handle((string) ($this->option('workspace') ?: base_path()), [
                'browser' => ! $this->option('list'),
                'repeat' => (bool) $this->option('repeat'),
                'fresh' => (bool) $this->option('fresh'),
                'states' => (array) $this->option('state'),
                'viewports' => (array) $this->option('viewport'),
                'workers' => (int) $this->option('workers'),
                'port' => (int) $this->option('port'),
            ], $json ? null : fn (string $message) => note($message));
            if ($json) {
                $this->writeJson($result);

                return self::SUCCESS;
            }
            table(['Status', 'Screens'], array_map(fn (string $status, int $count): array => [$status, (string) $count], array_keys($result['totals']['by_status']), $result['totals']['by_status']));
            note(match ($result['status']) {
                'unchanged' => 'Nothing changed since run '.$result['run_id'].'. Use --fresh to capture again.',
                'listed' => 'Listed the screens without opening a browser. Run php artisan molly:screens to photograph them.',
                default => $result['totals']['images'].' different images from '.$result['totals']['captures'].' visits.',
            });
            if ($result['changes'] !== null) {
                note('Since run '.$result['changes']['previous_run_id'].': '.count($result['changes']['changed']).' images changed, '.count($result['changes']['added']).' visits added, '.count($result['changes']['removed']).' removed.');
            }
            note('Catalogue: '.$result['catalog_path'].'. With the web interface on, open /'.config('molly.ui.prefix', 'molly').'/screens.');

            return self::SUCCESS;
        } catch (Throwable $exception) {
            return $this->reportException($exception);
        }
    }
}
