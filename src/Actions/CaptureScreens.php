<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\File;
use RuntimeException;
use Sifrious\Molly\Screens\AssembleCatalog;
use Sifrious\Molly\Screens\Confinement;
use Sifrious\Molly\Screens\ScreenPlan;
use Sifrious\Molly\Screens\ScreenRunner;
use Sifrious\Molly\Screens\ScreenSource;
use Sifrious\Molly\Screens\TargetApp;
use Sifrious\Molly\Workspace\Directory;
use Symfony\Component\Process\Process;

final class CaptureScreens
{
    private const DEFAULT_PORT = 47100;

    /** @var array<array-key, string> */
    private array $strings = [];

    /** @var array<string, list<mixed>> */
    private array $lists = [];

    public function __construct(
        private ScreenRunner $runner,
        private ScreenSource $source,
        private AssembleCatalog $assemble,
        private IndexScreenGraph $graph,
    ) {}

    /**
     * @param  array{browser?: bool, repeat?: bool, fresh?: bool, states?: list<string>, viewports?: list<string>, workers?: int, port?: int}  $options
     * @param  (callable(string): void)|null  $progress
     * @return array{status: string, catalog_path: string, run_id: string, captured: bool, totals: array<string, mixed>, changes: ?array<string, mixed>, graph: array<string, mixed>}
     */
    public function handle(string $workspace, array $options = [], ?callable $progress = null): array
    {
        $progress ??= static function (string $message): void {};
        $root = realpath($workspace);
        if ($root === false || ! is_file($root.'/artisan') || ! is_file($root.'/vendor/autoload.php')) {
            throw new RuntimeException('SCREEN_WORKSPACE_INVALID: '.$workspace.' needs an artisan file and vendor/autoload.php. Run composer install there first.');
        }
        $directory = Directory::molly($root, 'screens');
        foreach (['images', 'runs', 'work'] as $child) {
            Directory::ensure(Directory::molly($root, 'screens/'.$child));
        }
        Directory::replaceFile($directory.'/.gitignore', "*\n", 'SCREEN_CATALOG_UNWRITABLE');
        $lock = fopen($directory.'/capture.lock', 'c');
        if ($lock === false || ! flock($lock, LOCK_EX | LOCK_NB)) {
            throw new RuntimeException('SCREEN_CAPTURE_RUNNING: Another capture of '.$root.' is running. Wait for it to finish.');
        }
        try {
            return $this->capture($root, $directory, $options, $progress);
        } finally {
            File::deleteDirectory($directory.'/work');
            flock($lock, LOCK_UN);
            fclose($lock);
        }
    }

    /**
     * @param  array<string, mixed>  $options
     * @param  callable(string): void  $progress
     * @return array<string, mixed>
     */
    private function capture(string $root, string $directory, array $options, callable $progress): array
    {
        $plan = ScreenPlan::load($root);
        $browser = $options['browser'] ?? true;
        $browser && $this->runner->requireInstalled();
        $confinement = Confinement::detect((bool) config('molly.sandbox.allow_unsafe'));
        $source = $this->source->observe($root);
        $renderer = ['playwright' => $this->runner->playwright(), 'runner_sha256' => $this->runner->sha256(), 'php' => PHP_VERSION, 'platform' => PHP_OS_FAMILY.' '.php_uname('m')];
        $scope = ['browser' => $browser, 'repeat' => (bool) ($options['repeat'] ?? false), 'states' => $options['states'] ?? [], 'viewports' => $options['viewports'] ?? []];
        $runId = substr(hash('sha256', json_encode([$source['sha256'], $plan->sha256, $renderer, $scope, $confinement->kind], JSON_THROW_ON_ERROR)), 0, 24);
        $catalogPath = $directory.'/catalog.json';
        $previous = is_file($catalogPath) ? json_decode((string) file_get_contents($catalogPath), true) : null;
        $previous = is_array($previous) ? $this->named($directory, $previous, $source) : null;
        if (is_array($previous) && ($previous['run_id'] ?? null) === $runId && ! ($options['fresh'] ?? false)) {
            return ['status' => 'unchanged', 'catalog_path' => $catalogPath, 'run_id' => $runId, 'captured' => $previous['captured'], 'totals' => $previous['totals'], 'changes' => null, 'graph' => $this->graph->handle($root, $previous)];
        }
        if (! $browser && is_array($previous) && ($previous['captured'] ?? false) && ($previous['source']['sha256'] ?? null) === $source['sha256'] && ($previous['plan_sha256'] ?? null) === $plan->sha256) {
            return ['status' => 'unchanged', 'catalog_path' => $catalogPath, 'run_id' => $previous['run_id'], 'captured' => true, 'totals' => $previous['totals'], 'changes' => null, 'graph' => $this->graph->handle($root, $previous)];
        }

        $before = $browser && is_array($previous) && ($previous['captured'] ?? false) ? ['run_id' => $previous['run_id'], 'images' => $this->images($previous)] : null;
        unset($previous);

        $work = $directory.'/work';
        File::cleanDirectory($work);
        $base = new TargetApp($root, $work.'/base', $plan, $confinement);
        $base->prepare();
        $progress('Reading the routes and views of '.$root);
        $base->artisan(['molly-probe:inventory', $base->directory.'/inventory.json']);
        $inventory = json_decode((string) file_get_contents($base->directory.'/inventory.json'), true, flags: JSON_THROW_ON_ERROR);

        [$states, $captures, $chromium] = $browser
            ? $this->visit($base, $plan, $inventory, $directory, $options, $progress)
            : [[], [], null];

        $header = [
            'run_id' => $runId,
            'workspace' => $root,
            'captured' => $browser,
            'confinement' => $confinement->kind,
            'source' => $source,
            'plan_sha256' => $plan->sha256,
            'default_plan' => $plan->isDefault,
            'clock' => $plan->clock,
            'renderer' => [...$renderer, 'chromium' => $chromium],
            'viewports' => $plan->viewports,
            'states' => $states,
        ];
        $catalog = $this->assemble->handle($header, $plan, $inventory, $captures, $this->source->blobs($root, AssembleCatalog::paths($inventory, $captures)));
        $this->write($directory, $catalog);

        return [
            'status' => $browser ? 'captured' : 'listed',
            'catalog_path' => $catalogPath,
            'run_id' => $runId,
            'captured' => $browser,
            'totals' => $catalog['totals'],
            'changes' => $before === null ? null : $this->changes($before, $catalog),
            'graph' => $this->graph->handle($root, $catalog),
        ];
    }

    /**
     * The same source under another branch name keeps its pictures and takes the new name.
     *
     * @param  array<string, mixed>  $catalog
     * @param  array{branch: ?string, commit: ?string, dirty: bool, sha256: string}  $source
     * @return array<string, mixed>
     */
    private function named(string $directory, array $catalog, array $source): array
    {
        if (($catalog['source']['sha256'] ?? null) !== $source['sha256'] || $catalog['source'] === $source) {
            return $catalog;
        }
        $catalog['source'] = $source;
        $this->write($directory, $catalog);

        return $catalog;
    }

    /** @param  array<string, mixed>  $catalog */
    private function write(string $directory, array $catalog): void
    {
        $json = json_encode($catalog, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE)."\n";
        Directory::replaceFile($directory.'/runs/'.$catalog['run_id'].'.json', $json, 'SCREEN_CATALOG_UNWRITABLE');
        Directory::replaceFile($directory.'/catalog.json', $json, 'SCREEN_CATALOG_UNWRITABLE');
    }

    /**
     * @param  array{routes: list<array<string, mixed>>, views: array<string, string>}  $inventory
     * @param  array<string, mixed>  $options
     * @param  callable(string): void  $progress
     * @return array{0: list<array<string, mixed>>, 1: list<array<string, mixed>>, 2: ?string}
     */
    private function visit(TargetApp $base, ScreenPlan $plan, array $inventory, string $directory, array $options, callable $progress): array
    {
        $chosenStates = $this->chosen($options['states'] ?? [], array_column($plan->states, 'key'), 'state');
        $chosenViewports = $this->chosen($options['viewports'] ?? [], array_column($plan->viewports, 'key'), 'viewport');
        $states = [];
        $jobs = [];
        $position = 0;
        foreach ($plan->states as $state) {
            if (! in_array($state['key'], $chosenStates, true)) {
                $position += 100;

                continue;
            }
            $progress('Building state '.$state['key']);
            $app = $base->copyTo(dirname($base->directory).'/state-'.$state['key']);
            foreach ($state['commands'] as $command) {
                $app->artisan($command);
            }
            $manifest = $this->manifest($app, $state);
            $urls = $this->urls($app, $plan, $inventory['routes'], $manifest['bindings']);
            $states[] = [
                'key' => $state['key'], 'title' => $state['title'], 'description' => $state['description'],
                'config_sha256' => $manifest['config_sha256'], 'fingerprint' => $manifest['fingerprint'],
                'personas' => array_map(fn (array $persona): array => ['key' => $persona['key'], 'name' => $persona['name']], $manifest['personas']),
            ];
            foreach ($manifest['personas'] as $personaIndex => $persona) {
                foreach ($plan->viewports as $viewportIndex => $viewport) {
                    if (! in_array($viewport['key'], $chosenViewports, true) || ! in_array($viewport['key'], $state['viewports'], true)) {
                        continue;
                    }
                    $jobs[] = [
                        'key' => $state['key'].'-'.$persona['key'].'-'.$viewport['key'],
                        'state' => $state['key'],
                        'app' => $app,
                        'persona' => $persona,
                        'viewport' => $viewport,
                        'start' => [...$state['start'], ...($persona['start'] ?? [])],
                        'bound_urls' => $urls,
                        'port' => ($options['port'] ?? self::DEFAULT_PORT) + $position + $personaIndex * 10 + $viewportIndex,
                    ];
                }
            }
            $position += 100;
        }
        // Stop before the first browser starts. The runner checks again as it starts each server.
        array_map(TargetApp::requireFreePort(...), array_column($jobs, 'port'));
        [$captures, $chromium] = $this->run($jobs, $plan, $inventory['routes'], $directory, (bool) ($options['repeat'] ?? false), max(1, (int) ($options['workers'] ?? 4)), $progress);

        return [$states, $captures, $chromium];
    }

    /**
     * @param  list<array<string, mixed>>  $jobs
     * @param  list<array<string, mixed>>  $routes
     * @param  callable(string): void  $progress
     * @return array{0: list<array<string, mixed>>, 1: ?string}
     */
    private function run(array $jobs, ScreenPlan $plan, array $routes, string $directory, bool $repeat, int $workers, callable $progress): array
    {
        $waiting = $jobs;
        $running = [];
        $captures = [];
        $chromium = null;
        try {
            while ($waiting !== [] || $running !== []) {
                while ($waiting !== [] && count($running) < $workers) {
                    $job = array_shift($waiting);
                    $progress('Visiting '.$job['key']);
                    $running[$job['key']] = $this->start($job, $plan, $routes, $directory, $repeat);
                }
                foreach ($running as $key => $active) {
                    if ($active['browser']->isRunning()) {
                        continue;
                    }
                    unset($running[$key]);
                    [$rows, $version] = $this->results($active);
                    $chromium = $version;
                    array_push($captures, ...$rows);
                    $progress('Finished '.$key.': '.count(array_filter($rows, fn (array $row): bool => $row['outcome'] === 'captured')).' of '.count($rows).' visits captured');
                }
                usleep(100_000);
            }
        } finally {
            foreach ($running as $active) {
                $active['browser']->stop(5);
            }
        }

        return [$captures, $chromium];
    }

    /**
     * @param  array<string, mixed>  $job
     * @param  list<array<string, mixed>>  $routes
     * @return array{key: string, job: array<string, mixed>, browser: Process, results: string}
     */
    private function start(array $job, ScreenPlan $plan, array $routes, string $directory, bool $repeat): array
    {
        $app = $job['app']->copyTo($directory.'/work/job-'.$job['key']);
        File::move($app->database(), $app->directory.'/snapshot.sqlite');
        $results = $app->directory.'/results.jsonl';
        File::put($app->directory.'/job.json', json_encode([
            'base_url' => TargetApp::url($job['port']),
            'server' => $app->server($job['port']),
            'clock' => $plan->clock,
            'persona' => $job['persona'],
            'viewport' => $job['viewport'],
            'start' => $job['start'],
            'bound_urls' => $job['bound_urls'],
            'routes' => (object) array_map(fn (array $route): array => ['uri' => $route['uri']], array_column($routes, null, 'id')),
            'exclude' => $plan->exclude,
            'variants' => (object) $plan->variants,
            'interactions' => $plan->interactions,
            'max_per_route' => $plan->maxPerRoute,
            'repeat' => $repeat,
            'settle_ms' => 3000,
            'page_timeout_ms' => 20000,
            'database' => ['snapshot' => $app->directory.'/snapshot.sqlite', 'live' => $app->database()],
            'request_numbers' => $app->directory.'/storage/molly-requests',
            'images' => $directory.'/images',
            'results' => $results,
        ], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES));
        File::put($results, '');
        File::copy($app->directory.'/snapshot.sqlite', $app->database());

        return ['key' => $job['key'], 'job' => $job, 'browser' => $this->runner->start($app->directory.'/job.json'), 'results' => $results];
    }

    /**
     * @param  array{key: string, job: array<string, mixed>, browser: Process, results: string}  $active
     * @return array{0: list<array<string, mixed>>, 1: string}
     */
    private function results(array $active): array
    {
        $rows = [];
        foreach (File::lines($active['results'])->filter() as $line) {
            $rows[] = $this->shared(json_decode($line, true, flags: JSON_THROW_ON_ERROR));
        }
        $last = end($rows);
        if (($last['type'] ?? null) !== 'done') {
            throw new RuntimeException('SCREEN_VISIT_STOPPED: The browser stopped during '.$active['key'].'. '.($last['error'] ?? mb_substr(trim($active['browser']->getErrorOutput()), 0, 1500)));
        }
        $identity = ['state' => $active['job']['state'], 'persona' => $active['job']['persona']['key'], 'viewport' => $active['job']['viewport']['key']];

        return [array_values(array_map(fn (array $row): array => [...$row, ...$identity], array_filter($rows, fn (array $row): bool => $row['type'] === 'capture'))), $last['chromium']];
    }

    /**
     * Keeps one copy of each repeated path, table and link, and of each repeated list of them. A large app repeats them across thousands of captures.
     *
     * @param  array<array-key, mixed>  $row
     * @return array<array-key, mixed>
     */
    private function shared(array $row): array
    {
        foreach ($row as $key => $value) {
            if (is_array($value)) {
                $row[$key] = $this->shared($value);
            } elseif (is_string($value)) {
                $row[$key] = $this->strings[$value] ??= $value;
            }
        }

        return array_is_list($row) ? $this->lists[hash('xxh128', serialize($row))] ??= $row : $row;
    }

    /**
     * @param  array<string, mixed>  $state
     * @return array{config_sha256: ?string, fingerprint: string, personas: list<array<string, mixed>>, bindings: array<string, list<array<string, mixed>>>}
     */
    private function manifest(TargetApp $app, array $state): array
    {
        $guest = ['key' => 'guest', 'name' => 'Signed out', 'guard' => null, 'user_id' => null, 'start' => []];
        if ($state['manifest'] === null) {
            return ['config_sha256' => null, 'fingerprint' => (string) hash_file('sha256', $app->database()), 'personas' => [$guest], 'bindings' => []];
        }
        $output = $app->artisan($state['manifest']);
        $manifest = json_decode(substr($output, (int) strpos($output, '{')), true);
        if (! is_array($manifest) || ($manifest['schema'] ?? null) !== 'molly.screen-state/1' || ! is_array($manifest['personas'] ?? null) || $manifest['personas'] === []) {
            throw new RuntimeException('SCREEN_STATE_INVALID: php artisan '.implode(' ', $state['manifest']).' must print a molly.screen-state/1 document with at least one persona.');
        }
        foreach ($manifest['personas'] as $persona) {
            preg_match('/\A[a-z0-9][a-z0-9-]{0,59}\z/', (string) ($persona['key'] ?? '')) === 1 || throw new RuntimeException('SCREEN_STATE_INVALID: A persona in state '.$state['key'].' has no usable key.');
        }

        return [
            'config_sha256' => $manifest['config_sha256'] ?? null,
            'fingerprint' => (string) ($manifest['fingerprint'] ?? hash_file('sha256', $app->database())),
            'personas' => array_map(fn (array $persona): array => [...$guest, ...$persona], $manifest['personas']),
            'bindings' => (array) ($manifest['bindings'] ?? []),
        ];
    }

    /**
     * @param  list<array<string, mixed>>  $routes
     * @param  array<string, list<array<string, mixed>>>  $bindings
     * @return list<string>
     */
    private function urls(TargetApp $app, ScreenPlan $plan, array $routes, array $bindings): array
    {
        $requests = [];
        $direct = [];
        foreach ($routes as $route) {
            if (AssembleCatalog::exclusion($plan, $route) !== null) {
                continue;
            }
            $shared = array_filter($bindings['*'] ?? [], fn (array $set): bool => array_diff($route['required_parameters'], array_keys($set)) === [] && array_diff(array_keys($set), $route['parameters']) === []);
            $sets = array_slice($bindings[$route['id']] ?? array_values($shared), 0, $plan->maxPerRoute);
            if ($sets !== [] && $route['name'] !== null) {
                foreach ($sets as $set) {
                    $requests[] = ['route' => $route['name'], 'parameters' => $set];
                }
            } elseif ($route['required_parameters'] === []) {
                $direct[] = '/'.ltrim((string) preg_replace('~/?\{[^}]+\?\}~', '', $route['uri']), '/');
            }
        }
        File::put($app->directory.'/bindings.json', json_encode($requests, JSON_THROW_ON_ERROR));
        $app->artisan(['molly-probe:urls', $app->directory.'/bindings.json', $app->directory.'/urls.json']);
        $urls = array_filter(json_decode((string) file_get_contents($app->directory.'/urls.json'), true, flags: JSON_THROW_ON_ERROR), is_string(...));

        return array_values(array_unique([...$direct, ...$urls]));
    }

    /**
     * @param  list<string>  $requested
     * @param  list<string>  $available
     * @return list<string>
     */
    private function chosen(array $requested, array $available, string $kind): array
    {
        $unknown = array_diff($requested, $available);
        $unknown === [] || throw new RuntimeException('SCREEN_'.strtoupper($kind).'_UNKNOWN: No '.$kind.' is named '.reset($unknown).'. Choose from '.implode(', ', $available).'.');

        return $requested === [] ? $available : $requested;
    }

    /**
     * @param  array{run_id: string, images: array<string, ?string>}  $before
     * @param  array<string, mixed>  $after
     * @return array{previous_run_id: string, changed: list<string>, added: list<string>, removed: list<string>}
     */
    private function changes(array $before, array $after): array
    {
        [$old, $new] = [$before['images'], $this->images($after)];

        return [
            'previous_run_id' => $before['run_id'],
            'changed' => array_keys(array_filter($new, fn (?string $image, string $key): bool => array_key_exists($key, $old) && $old[$key] !== $image, ARRAY_FILTER_USE_BOTH)),
            'added' => array_keys(array_diff_key($new, $old)),
            'removed' => array_keys(array_diff_key($old, $new)),
        ];
    }

    /**
     * @param  array<string, mixed>  $catalog
     * @return array<string, ?string>
     */
    private function images(array $catalog): array
    {
        $images = [];
        foreach ($catalog['screens'] as $screen) {
            foreach ($screen['captures'] as $capture) {
                $images[$screen['id'].' '.$capture['state'].'/'.$capture['persona'].'/'.$capture['viewport'].' '.$capture['url']] = $capture['image_sha256'];
            }
        }

        return $images;
    }
}
