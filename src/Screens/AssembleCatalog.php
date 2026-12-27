<?php

namespace Sifrious\Molly\Screens;

final class AssembleCatalog
{
    public const SCHEMA = 'molly.screen-catalog/1';

    private const CAPTURE_KEYS = [
        'state', 'persona', 'viewport', 'url', 'final_url', 'outcome', 'http_status', 'title', 'image_sha256', 'width', 'height',
        'truncated', 'dom_sha256', 'views', 'files', 'tables', 'console_errors', 'failed_requests', 'repeat', 'error',
    ];

    /**
     * @param  array<string, mixed>  $header
     * @param  array{routes: list<array<string, mixed>>, views: array<string, string>}  $inventory
     * @param  list<array<string, mixed>>  $captures
     * @param  array<string, string>  $blobs
     * @return array<string, mixed>
     */
    public function handle(array $header, ScreenPlan $plan, array $inventory, array $captures, array $blobs = []): array
    {
        ksort($blobs, SORT_STRING);
        $positions = array_flip(array_map(strval(...), array_keys($blobs)));
        $listed = [];
        foreach ($captures as $index => $capture) {
            $files = $this->positions($capture['files'] ?? [], $positions);
            $captures[$index]['files'] = $listed[hash('xxh128', serialize($files))] ??= $files;
        }
        $routes = array_column($inventory['routes'], null, 'id');
        $captured = [];
        $links = [];
        foreach ($captures as $capture) {
            $captured[$capture['screen']][] = $capture;
            $links[$capture['screen']] = array_values(array_unique([...($links[$capture['screen']] ?? []), ...$capture['links_to']]));
        }

        $screens = [];
        foreach ($routes as $id => $route) {
            $screens[$id] = $this->routeScreen((string) $id, $route, $captured[$id] ?? [], $plan, $header['captured']);
        }
        foreach ($captured as $id => $rows) {
            $screens[$id] ??= $this->routeScreen((string) $id, $routes[$rows[0]['route']], $rows, $plan, true);
        }
        $renderedBy = [];
        foreach ($screens as $id => $screen) {
            foreach ($screen['captures'] as $capture) {
                foreach ($capture['outcome'] === 'captured' ? $capture['views'] : [] as $view) {
                    $renderedBy[$view][$id] = true;
                }
            }
        }
        foreach ($inventory['views'] as $view => $file) {
            $screens['view:'.$view] = $this->viewScreen($view, $file, array_keys($renderedBy[$view] ?? []), $header['captured']);
        }
        ksort($screens, SORT_STRING);
        $screens = $this->withLinks($screens, $links);

        $byStatus = array_count_values(array_column($screens, 'status'));
        ksort($byStatus);
        $kinds = array_count_values(array_column($screens, 'kind'));
        ksort($kinds);

        return [
            'schema' => self::SCHEMA,
            ...$header,
            'files' => array_map(fn (string $path, string $blob): array => ['path' => $path, 'blob' => $blob], array_map(strval(...), array_keys($blobs)), $blobs),
            'screens' => array_values($screens),
            'totals' => ['screens' => count($screens), 'by_kind' => $kinds, 'by_status' => $byStatus, 'captures' => count($captures), 'images' => count(array_unique(array_filter(array_column($captures, 'image_sha256'))))],
        ];
    }

    /**
     * Every path the captures and views name.
     *
     * @param  array{routes: list<array<string, mixed>>, views: array<string, string>}  $inventory
     * @param  list<array<string, mixed>>  $captures
     * @return list<string>
     */
    public static function paths(array $inventory, array $captures): array
    {
        $paths = array_fill_keys($inventory['views'], true);
        foreach ($captures as $capture) {
            foreach ($capture['files'] ?? [] as $files) {
                $paths += array_fill_keys($files, true);
            }
        }

        return array_map(strval(...), array_keys($paths));
    }

    /**
     * @param  array<string, list<string>>  $files
     * @param  array<string, int>  $positions
     * @return list<array{role: string, files: list<int>}>
     */
    private function positions(array $files, array $positions): array
    {
        ksort($files);
        $roles = [];
        foreach ($files as $role => $paths) {
            $listed = array_values(array_intersect_key($positions, array_flip($paths)));
            sort($listed);
            $listed === [] || $roles[] = ['role' => $role, 'files' => $listed];
        }

        return $roles;
    }

    /**
     * @param  array<string, mixed>  $route
     * @param  list<array<string, mixed>>  $captures
     * @return array<string, mixed>
     */
    private function routeScreen(string $id, array $route, array $captures, ScreenPlan $plan, bool $ran): array
    {
        $captures = array_map(fn (array $capture): array => array_combine(self::CAPTURE_KEYS, array_map(fn (string $key): mixed => $capture[$key] ?? null, self::CAPTURE_KEYS)), $captures);
        usort($captures, fn (array $a, array $b): int => [$a['state'], $a['persona'], $a['viewport'], $a['url']] <=> [$b['state'], $b['persona'], $b['viewport'], $b['url']]);
        $views = array_values(array_unique(array_merge(...array_map(fn (array $capture): array => $capture['outcome'] === 'captured' ? $capture['views'] : [], $captures))));
        sort($views);
        [$status, $reason] = $captures === [] ? $this->uncaptured($route, $plan, $ran) : $this->outcome($captures);
        $variant = strlen($id) > strlen($route['id']) ? substr($id, strlen($route['id']) + 1) : null;

        return [
            'id' => $id,
            'kind' => 'route',
            'name' => $route['name'] ?? $route['id'],
            'variant' => $variant,
            'uri' => $route['uri'],
            'action' => $route['action'],
            'middleware' => $route['middleware'],
            'parameters' => $route['parameters'],
            'views' => $views,
            'source_file' => null,
            'status' => $status,
            'reason' => $reason,
            'captures' => $captures,
        ];
    }

    /**
     * @param  list<array<string, mixed>>  $captures
     * @return array{0: string, 1: ?string}
     */
    private function outcome(array $captures): array
    {
        $outcomes = array_count_values(array_column($captures, 'outcome'));
        $firstError = fn (string $outcome): ?string => collect($captures)->firstWhere('outcome', $outcome)['error'] ?? null;
        if (isset($outcomes['captured'])) {
            return isset($outcomes['failed']) ? ['partial', $outcomes['failed'].' of '.count($captures).' captures failed. '.$firstError('failed')] : ['captured', null];
        }
        if (isset($outcomes['failed'])) {
            return ['failed', $firstError('failed')];
        }
        if (isset($outcomes['not_html'])) {
            return ['not_html', $firstError('not_html')];
        }

        return ['redirects', 'Every visit was sent to '.implode(', ', array_unique(array_column($captures, 'final_url'))).'.'];
    }

    /**
     * @param  array<string, mixed>  $route
     * @return array{0: string, 1: string}
     */
    private function uncaptured(array $route, ScreenPlan $plan, bool $ran): array
    {
        $rule = self::exclusion($plan, $route);
        if ($rule !== null) {
            return ['excluded', $rule];
        }
        if (! $ran) {
            return ['unreached', 'No browser has visited this screen yet.'];
        }

        return $route['required_parameters'] === []
            ? ['unreached', 'No state reached this route.']
            : ['unreached', 'It needs '.implode(', ', $route['required_parameters']).', and no state supplies a value or links to it.'];
    }

    /** @param  array<string, mixed>  $route */
    public static function exclusion(ScreenPlan $plan, array $route): ?string
    {
        $matches = fn (string $pattern, string $value): bool => preg_match('~\A'.str_replace('\*', '.*', preg_quote($pattern, '~')).'\z~', $value) === 1;
        foreach ($plan->exclude as $rule) {
            if ((isset($rule['route']) && $matches($rule['route'], $route['id'])) || (isset($rule['uri']) && $matches($rule['uri'], $route['uri']))) {
                return $rule['reason'];
            }
        }

        return null;
    }

    /**
     * @param  list<string>  $screens
     * @return array<string, mixed>
     */
    private function viewScreen(string $view, string $file, array $screens, bool $ran): array
    {
        sort($screens);

        return [
            'id' => 'view:'.$view,
            'kind' => 'view',
            'name' => $view,
            'variant' => null,
            'uri' => null,
            'action' => null,
            'middleware' => [],
            'parameters' => [],
            'views' => [],
            'source_file' => $file,
            'status' => $screens === [] ? 'unrendered' : 'rendered',
            'reason' => $screens !== [] ? null : ($ran ? 'No captured page rendered this view.' : 'No browser has visited the app yet.'),
            'captures' => [],
            'rendered_by' => $screens,
        ];
    }

    /**
     * @param  array<string, array<string, mixed>>  $screens
     * @param  array<string, list<string>>  $links
     * @return array<string, array<string, mixed>>
     */
    private function withLinks(array $screens, array $links): array
    {
        $incoming = [];
        foreach ($links as $from => $targets) {
            foreach ($targets as $target) {
                $incoming[$target][$from] = true;
            }
        }
        $slugs = [];
        foreach ($screens as $id => $screen) {
            $slug = trim((string) preg_replace('/[^a-z0-9]+/', '-', strtolower($id)), '-') ?: 'root';
            $slug = isset($slugs[$slug]) ? $slug.'-'.substr(hash('sha256', $id), 0, 8) : $slug;
            $slugs[$slug] = true;
            $to = array_values(array_filter($links[$id] ?? [], fn (string $target): bool => isset($screens[$target])));
            $from = $screen['kind'] === 'view' ? $screen['rendered_by'] : array_keys($incoming[$id] ?? []);
            sort($to);
            sort($from);
            unset($screen['rendered_by']);
            $screens[$id] = ['id' => $id, 'slug' => $slug, ...$screen, 'links_to' => $to, 'linked_from' => array_map(strval(...), $from)];
        }

        return $screens;
    }
}
