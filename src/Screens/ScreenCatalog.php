<?php

namespace Sifrious\Molly\Screens;

use Illuminate\Support\Arr;
use RuntimeException;
use Sifrious\Molly\Workspace\Directory;

final class ScreenCatalog
{
    public const SCHEMA = 'molly.screen-catalog/1';

    public const FILE = 'screens/catalog.json';

    public const IMAGES = 'screens/images';

    public const STATUSES = [
        'captured' => 'Captured',
        'partial' => 'Partly captured',
        'failed' => 'Failed',
        'unreached' => 'Not reached',
        'excluded' => 'Excluded',
        'redirects' => 'Redirects',
        'not_html' => 'Not an HTML page',
        'rendered' => 'Rendered',
        'unrendered' => 'Not rendered',
    ];

    public const FILTERS = [
        'q' => 'Search',
        'status' => 'Status',
        'kind' => 'Kind',
        'state' => 'State',
        'persona' => 'Persona',
        'viewport' => 'Viewport',
    ];

    private const CAPTURE_FILTERS = ['state', 'persona', 'viewport'];

    /**
     * @param  'workspace'|'missing'|'unreadable'|'schema'|null  $problem
     * @param  array<string, mixed>  $about
     * @param  list<array<string, mixed>>  $routes
     * @param  list<array<string, mixed>>  $views
     */
    private function __construct(
        public readonly string $workspace,
        public readonly ?string $problem,
        public readonly ?string $message,
        public readonly array $about = [],
        public readonly array $routes = [],
        public readonly array $views = [],
    ) {}

    public static function read(string $workspace): self
    {
        try {
            $file = Directory::molly($workspace, self::FILE);
            $images = Directory::molly($workspace, self::IMAGES);
        } catch (RuntimeException $exception) {
            return new self($workspace, 'workspace', $exception->getMessage());
        }

        if (! file_exists($file)) {
            return new self($workspace, 'missing', $file.' does not exist.');
        }

        [$contents, $reason] = Directory::attempt(fn () => is_file($file) ? file_get_contents($file) : false);
        if ($contents === false) {
            return new self($workspace, 'unreadable', 'Molly could not read '.$file.' ('.($reason ?: 'it is not a file').').');
        }

        $data = json_decode($contents, true);
        if (json_last_error() !== JSON_ERROR_NONE) {
            return new self($workspace, 'unreadable', $file.' is not valid JSON ('.json_last_error_msg().').');
        }

        $schema = is_array($data) ? self::text($data['schema'] ?? null) : null;
        if ($schema !== self::SCHEMA) {
            return new self($workspace, 'schema', $file.($schema === null ? ' does not name a schema' : ' uses the schema '.$schema).'. This page reads '.self::SCHEMA.'.');
        }

        $invalid = self::invalidRow($data['screens'] ?? null);
        if ($invalid !== null) {
            return new self($workspace, 'schema', $file.' does not match '.self::SCHEMA.': '.$invalid);
        }

        $paths = array_map(fn (array $file): string => self::text($file['path'] ?? null) ?? '', self::rows($data['files'] ?? null));
        $screens = array_map(fn (array $row): array => self::screen($row, $images, $paths), $data['screens']);
        usort($screens, fn (array $a, array $b): int => [$a['group'], $a['uri'] ?? '', $a['name'], $a['variant'] ?? '', $a['slug']] <=> [$b['group'], $b['uri'] ?? '', $b['name'], $b['variant'] ?? '', $b['slug']]);

        return new self(
            $workspace,
            null,
            null,
            self::about($data),
            array_values(array_filter($screens, fn (array $screen): bool => $screen['kind'] === 'route')),
            array_values(array_filter($screens, fn (array $screen): bool => $screen['kind'] === 'view')),
        );
    }

    public static function label(string $status): string
    {
        return self::STATUSES[$status] ?? $status;
    }

    /** @return list<array<string, mixed>> */
    public function screens(): array
    {
        return [...$this->routes, ...$this->views];
    }

    /** @return array<string, mixed>|null */
    public function find(string $slug): ?array
    {
        return Arr::first($this->screens(), fn (array $screen): bool => $screen['slug'] === $slug);
    }

    /** @return array<string, mixed>|null */
    public function route(string $id): ?array
    {
        return Arr::first($this->routes, fn (array $screen): bool => $screen['id'] === $id);
    }

    /** @return array<string, mixed>|null */
    public function view(string $name): ?array
    {
        return Arr::first($this->views, fn (array $screen): bool => $screen['name'] === $name || $screen['id'] === $name);
    }

    /** @return array{previous: array<string, mixed>|null, next: array<string, mixed>|null} */
    public function neighbours(string $slug): array
    {
        $screens = $this->screens();
        $position = (int) array_search($slug, array_column($screens, 'slug'), true);

        return ['previous' => $screens[$position - 1] ?? null, 'next' => $screens[$position + 1] ?? null];
    }

    /** @return array{status: array<string, int>, routes: int, changed: int, changed_screens: int} */
    public function counts(): array
    {
        $changed = array_map(fn (array $screen): int => count(self::changed($screen['captures'])), $this->routes);

        return [
            'status' => array_count_values(array_column($this->screens(), 'status')),
            'routes' => count(array_unique(array_map(fn (array $screen): string => $screen['name']."\n".$screen['uri'], $this->routes))),
            'changed' => array_sum($changed),
            'changed_screens' => count(array_filter($changed)),
        ];
    }

    /**
     * @param  list<array<string, mixed>>  $captures
     * @return list<array<string, mixed>>
     */
    public static function changed(array $captures): array
    {
        return array_values(array_filter($captures, fn (array $capture): bool => $capture['repeat'] === 'different'));
    }

    /**
     * Captures of the route, or for a view the captures of every route that rendered it.
     *
     * @param  array<string, mixed>  $screen
     * @param  array<string, string>  $filters
     * @return list<array<string, mixed>>
     */
    public function captures(array $screen, array $filters = []): array
    {
        $captures = $screen['kind'] === 'route' ? $screen['captures'] : array_merge(...array_map(
            fn (array $route): array => self::capturesRendering($route, $screen),
            $this->routes,
        ));
        $wanted = array_intersect_key($filters, array_flip(self::CAPTURE_FILTERS));

        return array_values(array_filter($captures, fn (array $capture): bool => array_intersect_key($capture, $wanted) == $wanted));
    }

    /**
     * @param  array<string, mixed>  $route
     * @param  array<string, mixed>  $view
     * @return list<array<string, mixed>>
     */
    public static function capturesRendering(array $route, array $view): array
    {
        return array_values(array_filter($route['captures'], fn (array $capture): bool => in_array($view['name'], $capture['views'], true)));
    }

    /**
     * Prefers an image of a page that answered without an error or a redirect, then the plan's viewport order.
     *
     * @param  list<array<string, mixed>>  $captures
     * @return array<string, mixed>|null
     */
    public function best(array $captures): ?array
    {
        $viewports = array_flip(array_column($this->about['viewports'], 'key'));
        $rank = fn (array $capture): array => [
            $capture['image'] === null,
            $capture['error'] !== null || $capture['http_status'] >= 400,
            $capture['redirected'],
            $viewports[$capture['viewport']] ?? PHP_INT_MAX,
        ];
        usort($captures, fn (array $a, array $b): int => $rank($a) <=> $rank($b));

        return $captures[0] ?? null;
    }

    /**
     * @param  array<string, string>  $filters
     * @return list<array<string, mixed>>
     */
    public function matching(array $filters): array
    {
        return array_values(array_filter($this->screens(), fn (array $screen): bool => $this->matches($screen, $filters)));
    }

    /**
     * @param  array<string, string>  $filters
     * @return list<array{filter: string, value: string, alone: int, without: int}>
     */
    public function explainNoMatch(array $filters): array
    {
        return array_map(fn (string $filter, string $value): array => [
            'filter' => $filter,
            'value' => $value,
            'alone' => count($this->matching([$filter => $value])),
            'without' => count($this->matching(array_diff_key($filters, [$filter => true]))),
        ], array_keys($filters), $filters);
    }

    /** @return array<string, array<string, string>> */
    public function options(): array
    {
        $personas = array_merge(...array_column($this->about['states'], 'personas'));

        return [
            'status' => array_intersect_key(self::STATUSES, array_flip(array_column($this->screens(), 'status'))),
            'kind' => ['route' => 'Routes', 'view' => 'Blade views'],
            'state' => array_column($this->about['states'], 'title', 'key'),
            'persona' => array_column($personas, 'name', 'key'),
            'viewport' => array_map(
                fn (array $viewport): string => $viewport['key'].' ('.$viewport['width'].' by '.$viewport['height'].')',
                array_column($this->about['viewports'], null, 'key'),
            ),
        ];
    }

    public function command(): string
    {
        $workspace = preg_match('#\A[A-Za-z0-9/._-]+\z#', $this->workspace) === 1 ? $this->workspace : escapeshellarg($this->workspace);

        return 'php artisan molly:screens --workspace='.$workspace;
    }

    public function stateTitle(string $key): string
    {
        return array_column($this->about['states'], 'title', 'key')[$key] ?? $key;
    }

    public function personaName(string $key): string
    {
        return $this->options()['persona'][$key] ?? $key;
    }

    public function imagePath(string $sha256): ?string
    {
        $referenced = array_merge(...array_map(fn (array $screen): array => array_column($screen['captures'], 'image_sha256'), $this->screens()));
        if (preg_match('/\A[0-9a-f]{64}\z/', $sha256) !== 1 || ! in_array($sha256, $referenced, true)) {
            return null;
        }

        try {
            $path = Directory::molly($this->workspace, self::IMAGES.'/'.$sha256.'.png');
        } catch (RuntimeException) {
            return null;
        }

        return is_file($path) ? $path : null;
    }

    /**
     * @param  array<string, mixed>  $screen
     * @param  array<string, string>  $filters
     */
    private function matches(array $screen, array $filters): bool
    {
        $text = mb_strtolower(implode("\n", [$screen['name'], $screen['variant'], $screen['uri'], $screen['source_file'], ...$screen['views']]));

        return (! isset($filters['q']) || str_contains($text, mb_strtolower($filters['q'])))
            && (! isset($filters['status']) || $screen['status'] === $filters['status'])
            && (! isset($filters['kind']) || $screen['kind'] === $filters['kind'])
            && (array_intersect_key($filters, array_flip(self::CAPTURE_FILTERS)) === [] || $this->captures($screen, $filters) !== []);
    }

    private static function invalidRow(mixed $rows): ?string
    {
        if (! is_array($rows) || ! array_is_list($rows)) {
            return 'screens is not a list.';
        }

        $slugs = [];
        foreach ($rows as $index => $row) {
            foreach (['id', 'slug', 'kind', 'name', 'status'] as $key) {
                if (! is_array($row) || self::text($row[$key] ?? null) === null) {
                    return 'screens['.$index.'] has no '.$key.'.';
                }
            }
            if (! in_array($row['kind'], ['route', 'view'], true)) {
                return 'screens['.$index.'] has the unknown kind '.$row['kind'].'.';
            }
            if (preg_match('/\A[a-z0-9-]+\z/', $row['slug']) !== 1) {
                return 'screens['.$index.'] has the slug '.$row['slug'].'. A slug uses lowercase letters, numbers and hyphens.';
            }
            if (isset($slugs[$row['slug']])) {
                return 'two screens use the slug '.$row['slug'].'.';
            }
            $slugs[$row['slug']] = true;
        }

        return null;
    }

    /**
     * @param  array<string, mixed>  $row
     * @param  list<string>  $paths
     * @return array<string, mixed>
     */
    private static function screen(array $row, string $images, array $paths): array
    {
        $uri = self::text($row['uri'] ?? null);
        $seen = [];
        $captures = [];
        foreach (self::rows($row['captures'] ?? null) as $data) {
            $capture = self::capture($data, $images, $paths);
            $cell = json_encode([$capture['state'], $capture['persona'], $capture['viewport']]);
            $seen[$cell] = ($seen[$cell] ?? 0) + 1;
            $captures[] = [...$capture, 'number' => $seen[$cell]];
        }

        return [
            'id' => $row['id'],
            'slug' => $row['slug'],
            'kind' => $row['kind'],
            'name' => $row['name'],
            'variant' => self::text($row['variant'] ?? null),
            'uri' => $uri,
            'group' => '/'.explode('/', ltrim((string) $uri, '/'))[0],
            'action' => self::text($row['action'] ?? null),
            'middleware' => self::texts($row['middleware'] ?? null),
            'views' => self::texts($row['views'] ?? null),
            'source_file' => self::text($row['source_file'] ?? null),
            'status' => $row['status'],
            'reason' => self::text($row['reason'] ?? null),
            'captures' => $captures,
            'links_to' => self::texts($row['links_to'] ?? null),
            'linked_from' => self::texts($row['linked_from'] ?? null),
        ];
    }

    /**
     * @param  array<string, mixed>  $data
     * @param  list<string>  $paths
     * @return array<string, mixed>
     */
    private static function capture(array $data, string $images, array $paths): array
    {
        $sha256 = self::text($data['image_sha256'] ?? null);
        $file = $images.'/'.$sha256.'.png';
        $saved = $sha256 !== null && preg_match('/\A[0-9a-f]{64}\z/', $sha256) === 1 && is_file($file) && ! is_link($file);
        $url = self::text($data['url'] ?? null);
        $final = self::text($data['final_url'] ?? null);

        return [
            'state' => self::text($data['state'] ?? null) ?? '',
            'persona' => self::text($data['persona'] ?? null) ?? '',
            'viewport' => self::text($data['viewport'] ?? null) ?? '',
            'url' => $url,
            'final_url' => $final,
            'redirected' => $final !== null && $final !== $url,
            'http_status' => self::size($data['http_status'] ?? null),
            'title' => self::text($data['title'] ?? null),
            'image_sha256' => $sha256,
            'image' => $saved ? $sha256 : null,
            'width' => self::size($data['width'] ?? null),
            'height' => self::size($data['height'] ?? null),
            'views' => self::texts($data['views'] ?? null),
            'files' => self::files($data['files'] ?? null, $paths),
            'tables' => self::texts($data['tables'] ?? null),
            'console_errors' => self::texts($data['console_errors'] ?? null),
            'failed_requests' => self::texts($data['failed_requests'] ?? null),
            'repeat' => self::text($data['repeat'] ?? null) ?? 'not_checked',
            'truncated' => ($data['truncated'] ?? null) === true,
            'error' => self::text($data['error'] ?? null),
        ];
    }

    /**
     * @param  array<string, mixed>  $data
     * @return array<string, mixed>
     */
    private static function about(array $data): array
    {
        $source = is_array($data['source'] ?? null) ? $data['source'] : [];
        $named = fn (array $row, string $label): array => [
            'key' => self::text($row['key'] ?? null) ?? '',
            $label => self::text($row[$label] ?? null) ?? self::text($row['key'] ?? null) ?? '',
        ];

        return [
            'branch' => self::text($source['branch'] ?? null),
            'commit' => self::text($source['commit'] ?? null),
            'dirty' => ($source['dirty'] ?? null) === true,
            'captured' => ($data['captured'] ?? null) !== false,
            'confinement' => self::text($data['confinement'] ?? null),
            'clock' => self::text($data['clock'] ?? null),
            'viewports' => array_map(fn (array $row): array => [
                'key' => self::text($row['key'] ?? null) ?? '',
                'width' => self::size($row['width'] ?? null) ?? 1440,
                'height' => self::size($row['height'] ?? null) ?? 1000,
            ], self::rows($data['viewports'] ?? null)),
            'states' => array_map(fn (array $row): array => [
                ...$named($row, 'title'),
                'description' => self::text($row['description'] ?? null),
                'personas' => array_map(fn (array $persona): array => $named($persona, 'name'), self::rows($row['personas'] ?? null)),
            ], self::rows($data['states'] ?? null)),
        ];
    }

    /**
     * @param  list<string>  $paths
     * @return array<string, list<string>>
     */
    private static function files(mixed $value, array $paths): array
    {
        $files = [];
        foreach (self::rows($value) as $used) {
            $positions = array_filter(is_array($used['files'] ?? null) ? $used['files'] : [], is_int(...));
            $files[self::text($used['role'] ?? null) ?? 'class'] = array_values(array_intersect_key($paths, array_flip($positions)));
        }

        return $files;
    }

    private static function text(mixed $value): ?string
    {
        return is_string($value) && $value !== '' ? $value : null;
    }

    private static function size(mixed $value): ?int
    {
        return is_int($value) && $value > 0 ? $value : null;
    }

    /** @return list<string> */
    private static function texts(mixed $value): array
    {
        return array_map(
            fn (mixed $item): string => is_string($item) ? $item : (string) json_encode($item, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE),
            is_array($value) ? array_values($value) : [],
        );
    }

    /** @return list<array<string, mixed>> */
    private static function rows(mixed $value): array
    {
        return array_values(array_filter(is_array($value) ? $value : [], is_array(...)));
    }
}
