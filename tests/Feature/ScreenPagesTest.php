<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Illuminate\Testing\TestResponse;

beforeEach(function () {
    config([
        'app.key' => 'base64:'.base64_encode(str_repeat('a', 32)),
        'session.driver' => 'array',
        'molly.ui.enabled' => true,
    ]);
    $this->workspace = sys_get_temp_dir().'/molly-screen-pages-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace);
    $this->catalog = File::json(__DIR__.'/../Fixtures/screens/catalog.json');
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
});

function saveScreenCatalog(string $workspace, array $catalog): void
{
    File::ensureDirectoryExists($workspace.'/.molly/screens/images');
    File::put($workspace.'/.molly/screens/catalog.json', json_encode($catalog, JSON_THROW_ON_ERROR));
    $png = base64_decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==');
    foreach (array_filter(array_column(array_merge(...array_column($catalog['screens'], 'captures')), 'image_sha256')) as $sha256) {
        if (preg_match('/\A[0-9a-f]{64}\z/', $sha256) === 1) {
            File::put($workspace.'/.molly/screens/images/'.$sha256.'.png', $png);
        }
    }
}

function screenPage(string $workspace, string $path = '', array $query = []): TestResponse
{
    return test()->get('/molly/screens'.$path.'?'.http_build_query(['workspace' => $workspace, ...$query]));
}

function screenPosition(array $catalog, string $slug): int
{
    return array_search($slug, array_column($catalog['screens'], 'slug'), true);
}

/** @return list<string> */
function tileNames(TestResponse $response): array
{
    preg_match_all('/class="screen-name">([^<]+)</', $response->getContent(), $matches);

    return $matches[1];
}

it('lists captured screens with real counts and the source they came from', function () {
    saveScreenCatalog($this->workspace, $this->catalog);

    $response = screenPage($this->workspace)
        ->assertOk()
        ->assertSeeInOrder(['8 routes', '9 screens', '5 Blade views'])
        ->assertSee('<b>3 of 9</b> screens captured', false)
        ->assertSee('<b>4 of 5</b> views rendered', false)
        ->assertSee('<b>1</b> partly captured', false)
        ->assertSee('<b>1</b> failed', false)
        ->assertSee('<b>1</b> not reached', false)
        ->assertSee('<b>1</b> excluded', false)
        ->assertSee('<b>1</b> image changed when captured again, on 1 screen', false)
        ->assertSee('c1a89ea9f2d0')
        ->assertSee('with uncommitted changes')
        ->assertSee('2026-01-15T15:00:00Z')
        ->assertSee('Nothing set up, Work in progress')
        ->assertSee('Variant: section=code')
        ->assertSee('No link or binding reached this route.')
        ->assertSee('resources/views/components/old-banner.blade.php')
        ->assertSee('loading="lazy"', false)
        ->assertSee('alt="home, state Work in progress, desktop viewport"', false)
        ->assertDontSee('No browser has run yet');

    expect(tileNames($response))->toBe(['home', 'admin.settings', 'auth.github', 'exports.show', 'projects.show', 'projects.show', 'projects.archive', 'reports.show', 'tasks.index']);
});

it('keeps the workspace on every link to a screen page', function () {
    saveScreenCatalog($this->workspace, $this->catalog);

    foreach (['', '/projects-show', '/layouts-app-view'] as $path) {
        preg_match_all('#(?:href|src)="([^"]*/molly/screens[^"]*)"#', screenPage($this->workspace, $path)->assertOk()->getContent(), $matches);

        $links = array_values(array_diff($matches[1], [route('molly.screens.index')]));
        expect($links)->not->toBeEmpty()->each->toContain('workspace='.urlencode($this->workspace));
    }
});

it('filters screens', function (array $filters, array $names, string $showing) {
    saveScreenCatalog($this->workspace, $this->catalog);

    $response = screenPage($this->workspace, '', $filters)->assertOk()->assertSee($showing);

    expect(tileNames($response))->toBe($names);
})->with([
    'name' => [['q' => 'REPORTS'], ['reports.show'], 'Showing 1 of 9 screens and 0 of 5 Blade views'],
    'uri' => [['q' => '{export}'], ['exports.show'], 'Showing 1 of 9 screens and 0 of 5'],
    'view' => [['q' => 'layouts.app'], ['home', 'projects.show', 'projects.show', 'tasks.index'], 'Showing 4 of 9 screens and 1 of 5'],
    'status' => [['status' => 'excluded'], ['auth.github'], 'Showing 1 of 9 screens and 0 of 5'],
    'kind' => [['kind' => 'view'], [], 'Showing 0 of 9 screens and 5 of 5'],
    'state' => [['state' => 'empty'], ['home', 'tasks.index'], 'Showing 2 of 9 screens and 3 of 5'],
    'persona' => [['persona' => 'reviewer'], ['home', 'projects.show', 'projects.show', 'tasks.index'], 'Showing 4 of 9 screens and 4 of 5'],
    'viewport' => [['viewport' => 'mobile'], ['home', 'projects.show', 'projects.show', 'tasks.index'], 'Showing 4 of 9 screens and 4 of 5'],
    'combined' => [['status' => 'partial', 'state' => 'empty', 'viewport' => 'mobile'], ['tasks.index'], 'Showing 1 of 9 screens and 0 of 5'],
]);

it('names the filter that excluded everything', function () {
    saveScreenCatalog($this->workspace, $this->catalog);

    screenPage($this->workspace, '', ['q' => 'invoices', 'kind' => 'route'])
        ->assertOk()
        ->assertSee('Search "invoices" matches nothing in this catalogue.', false)
        ->assertSee('Remove Search "invoices"', false)
        ->assertDontSee('Kind "Routes" matches nothing', false);

    screenPage($this->workspace, '', ['status' => 'excluded', 'kind' => 'view'])
        ->assertSee('Each filter matches something alone, but nothing matches all of them.')
        ->assertSee('Remove Kind "Blade views"', false)
        ->assertSee('Remove Status "Excluded"', false);
});

it('ignores filters that are not text', function () {
    saveScreenCatalog($this->workspace, $this->catalog);

    screenPage($this->workspace, '', ['q' => ['a'], 'status' => ['b' => 'c']])->assertOk()->assertSee('Showing 9 of 9 screens');
});

it('distinguishes a missing, unreadable and wrong catalogue', function (?string $contents, string $heading, string $detail) {
    if ($contents !== null) {
        File::ensureDirectoryExists($this->workspace.'/.molly/screens');
        File::put($this->workspace.'/.molly/screens/catalog.json', $contents);
    }

    foreach (['', '/home'] as $path) {
        screenPage($this->workspace, $path)
            ->assertOk()
            ->assertSee($heading)
            ->assertSee($detail)
            ->assertSee('php artisan molly:screens --workspace='.$this->workspace);
    }
})->with([
    'missing' => [null, 'No catalogue yet', 'does not exist'],
    'truncated JSON' => ['{"schema":', 'The catalogue cannot be read', 'is not valid JSON'],
    'another schema' => ['{"schema":"molly.screen-catalog/2"}', 'The catalogue has the wrong format', 'uses the schema molly.screen-catalog/2'],
    'no schema' => ['[]', 'The catalogue has the wrong format', 'does not name a schema'],
    'no screens' => ['{"schema":"molly.screen-catalog/1"}', 'The catalogue has the wrong format', 'screens is not a list'],
    'incomplete screen' => ['{"schema":"molly.screen-catalog/1","screens":[{"id":"home"}]}', 'The catalogue has the wrong format', 'screens[0] has no slug'],
]);

it('refuses a missing workspace and a linked .molly directory', function () {
    screenPage('/nonexistent/molly-screens')->assertOk()->assertSee('WORKSPACE_INVALID')->assertDontSee('No catalogue yet');

    $outside = $this->workspace.'-outside';
    saveScreenCatalog($outside, $this->catalog);
    symlink($outside.'/.molly', $this->workspace.'/.molly');
    $sha256 = $this->catalog['screens'][0]['captures'][0]['image_sha256'];

    try {
        screenPage($this->workspace)->assertOk()->assertSee('WORKSPACE_PATH_ESCAPE')->assertDontSee('projects.show');
        screenPage($this->workspace, '/images/'.$sha256)->assertNotFound();
    } finally {
        File::delete($this->workspace.'/.molly');
        File::deleteDirectory($outside);
    }
});

it('shows an empty catalogue without claiming anything was captured', function () {
    saveScreenCatalog($this->workspace, [...$this->catalog, 'states' => [], 'viewports' => [], 'screens' => []]);

    screenPage($this->workspace)->assertOk()->assertSee('0 of 0')->assertSee('The catalogue lists no routes.')->assertSee('The catalogue lists no Blade views.');
});

it('says when the list was built before a browser ran', function () {
    saveScreenCatalog($this->workspace, [...$this->catalog, 'captured' => false]);

    foreach (['', '/admin-settings'] as $path) {
        screenPage($this->workspace, $path)->assertOk()->assertSee('No browser has run yet.')->assertSee('php artisan molly:screens --workspace='.$this->workspace);
    }
});

it('shows a route with the selected capture', function () {
    saveScreenCatalog($this->workspace, $this->catalog);

    screenPage($this->workspace, '/projects-show')
        ->assertOk()
        ->assertSee('/projects/{project}')
        ->assertSee('ProjectController@show')
        ->assertSee('TypeError: menu is undefined at app.js:42')
        ->assertSee('GET /fonts/inter.woff2 404')
        ->assertSee('Same image when captured twice')
        ->assertSee('1440 by 2310 pixels')
        ->assertSee(e(route('molly.screens.show', ['slug' => 'projects-show-section-code', 'workspace' => $this->workspace])), false)
        ->assertSee(e(route('molly.screens.show', ['slug' => 'projects-show-view', 'workspace' => $this->workspace])), false)
        ->assertSeeInOrder(['billing.show', '(not in this catalogue)'])
        ->assertSee('Previous: exports.show')
        ->assertSee('Next: projects.show (section=code)');

    screenPage($this->workspace, '/projects-show', ['state' => 'in-progress', 'persona' => 'owner', 'viewport' => 'mobile'])
        ->assertSee('Image changed when captured again')->assertDontSee('TypeError');
    screenPage($this->workspace, '/projects-show', ['persona' => 'reviewer', 'viewport' => 'desktop'])
        ->assertSee('Not checked twice')->assertDontSee('Same image when captured twice');
    screenPage($this->workspace, '/projects-show', ['state' => 'empty'])
        ->assertSee('No capture matches state "empty"')->assertDontSee('id="capture"', false);
    screenPage($this->workspace, '/projects-show-section-code')
        ->assertSee('Variant: section=code')->assertSee('The page is taller than 12,000 pixels.');
    screenPage($this->workspace, '/home', ['state' => 'empty', 'viewport' => 'desktop'])
        ->assertSeeInOrder(['Redirected to', '/welcome']);
});

it('shows the branch, files and tables behind a capture', function () {
    $home = screenPosition($this->catalog, 'home');
    $this->catalog['source']['branch'] = 'feature/menu';
    $this->catalog['files'] = [['path' => 'app/Http/Controllers/HomeController.php', 'blob' => str_repeat('a', 40)], ['path' => 'resources/views/home.blade.php', 'blob' => str_repeat('b', 40)]];
    foreach ($this->catalog['screens'][$home]['captures'] as $index => $capture) {
        $this->catalog['screens'][$home]['captures'][$index] = [...$capture, 'files' => [['role' => 'controller', 'files' => [0]], ['role' => 'view', 'files' => [1, 99]]], 'tables' => ['menu_items']];
    }
    saveScreenCatalog($this->workspace, $this->catalog);

    screenPage($this->workspace)->assertSee('Branch feature/menu.');
    screenPage($this->workspace, '/home')->assertOk()
        ->assertSeeInOrder(['Controller file (1)', 'app/Http/Controllers/HomeController.php', 'View files (1)', 'resources/views/home.blade.php', 'Database tables (1)', 'menu_items'])
        ->assertDontSee('Other classes');
});

it('shows the status and reason of a screen that has no image', function (string $slug, string $status, string $reason) {
    saveScreenCatalog($this->workspace, $this->catalog);

    screenPage($this->workspace, '/'.$slug)->assertOk()->assertSee($status)->assertSee($reason)->assertDontSee('Same image when captured twice');
})->with([
    ['reports-show', 'Failed', 'The server returned HTTP 500.'],
    ['admin-settings', 'Not reached', 'No link or binding reached this route.'],
    ['auth-github', 'Excluded', 'Leaves the app for GitHub.'],
    ['exports-show', 'Not an HTML page', 'The response is text/csv.'],
]);

it('shows a Blade view with the screens that render it', function () {
    saveScreenCatalog($this->workspace, $this->catalog);

    $response = screenPage($this->workspace, '/projects-show-view')->assertOk()->assertSee('resources/views/projects/show.blade.php');
    expect(tileNames($response))->toBe(['projects.show', 'projects.show']);

    screenPage($this->workspace, '/components-old-banner-view')->assertOk()->assertSee('Not rendered')->assertSee('No captured screen rendered this view.');
});

it('keeps captures of the same state apart when a route was captured at two URLs', function () {
    $home = screenPosition($this->catalog, 'home');
    $second = [...$this->catalog['screens'][$home]['captures'][0], 'url' => '/?page=2', 'final_url' => '/?page=2'];
    $this->catalog['screens'][$home]['captures'][] = $second;
    saveScreenCatalog($this->workspace, $this->catalog);

    screenPage($this->workspace, '/home', ['state' => 'empty', 'persona' => 'owner', 'viewport' => 'desktop', 'number' => 2])
        ->assertOk()->assertSee('(URL 2)')->assertSee('/?page=2');
});

it('says when a listed image is not on disk', function () {
    saveScreenCatalog($this->workspace, $this->catalog);
    File::cleanDirectory($this->workspace.'/.molly/screens/images');

    screenPage($this->workspace)->assertOk()->assertSee('Image missing')->assertDontSee('<img', false);
    screenPage($this->workspace, '/home')->assertSee('The catalogue lists an image that is not in .molly/screens/images.');
});

it('answers 404 for an unknown screen', function () {
    saveScreenCatalog($this->workspace, $this->catalog);

    screenPage($this->workspace, '/invoices')->assertNotFound();
});

it('serves only images the catalogue lists', function () {
    saveScreenCatalog($this->workspace, $this->catalog);
    $images = $this->workspace.'/.molly/screens/images/';
    $listed = $this->catalog['screens'][0]['captures'][0]['image_sha256'];

    $response = screenPage($this->workspace, '/images/'.$listed)->assertOk()
        ->assertHeader('Content-Type', 'image/png')
        ->assertHeader('X-Content-Type-Options', 'nosniff');
    expect($response->headers->get('Cache-Control'))->toContain('private')->toContain('immutable')->toContain('max-age=31536000')->not->toContain('public');

    $unlisted = str_repeat('0', 64);
    File::put($images.$unlisted.'.png', 'unlisted');
    foreach ([$unlisted, strtoupper($listed), $listed.'.png', $listed.'%0A', '..%2Fcatalog.json', 'catalog.json'] as $name) {
        screenPage($this->workspace, '/images/'.$name)->assertNotFound();
    }

    File::put($this->workspace.'/secret.png', 'secret');
    File::delete($images.$listed.'.png');
    symlink($this->workspace.'/secret.png', $images.$listed.'.png');
    screenPage($this->workspace, '/images/'.$listed)->assertNotFound();

    File::delete($images.$listed.'.png');
    screenPage($this->workspace, '/images/'.$listed)->assertNotFound();
});

it('escapes catalogue text and links only to paths in the same application', function () {
    $attack = '"><script>alert(1)</script>';
    $home = screenPosition($this->catalog, 'home');
    foreach (['name', 'uri', 'action', 'reason', 'variant'] as $key) {
        $this->catalog['screens'][$home][$key] = $attack;
    }
    $this->catalog['screens'][$home]['links_to'] = $this->catalog['screens'][$home]['views'] = [$attack];
    $capture = [...$this->catalog['screens'][$home]['captures'][0], 'title' => $attack, 'error' => $attack, 'console_errors' => [$attack, ['text' => $attack]], 'viewport' => $attack];
    $this->catalog['states'][0]['title'] = $this->catalog['clock'] = $this->catalog['source']['commit'] = $attack;

    foreach (['javascript:alert(1)', '//example.com/x', '/\\example.com', 'https://example.com/', "/\t/example.com"] as $url) {
        $this->catalog['screens'][$home]['captures'] = [[...$capture, 'url' => $url, 'final_url' => $url.'?final']];
        saveScreenCatalog($this->app->basePath(), $this->catalog);
        try {
            $response = screenPage(base_path(), '/home')->assertOk()->assertDontSee('<script>alert(1)', false)->assertDontSee('href="'.e($url), false);
            expect($response->getContent())->toContain('&lt;script&gt;alert(1)');
            screenPage(base_path())->assertOk()->assertDontSee('<script>alert(1)', false);
        } finally {
            File::deleteDirectory(base_path('.molly/screens'));
        }
    }
    screenPage($this->workspace, '', ['q' => $attack])->assertDontSee('<script>alert(1)', false);
});

it('links a captured URL only when the workspace is this application', function () {
    saveScreenCatalog($this->workspace, $this->catalog);
    screenPage($this->workspace, '/projects-show')->assertSee('/projects/7')->assertDontSee('href="/projects/7"', false);

    saveScreenCatalog(base_path(), $this->catalog);
    try {
        $this->get('/molly/screens/projects-show')->assertOk()->assertSee('href="/projects/7"', false);
    } finally {
        File::deleteDirectory(base_path('.molly/screens'));
    }
});

it('links to the screens from the navigation', function () {
    $this->get('/molly')->assertOk()->assertSee('href="'.route('molly.screens.index').'"', false);
});
