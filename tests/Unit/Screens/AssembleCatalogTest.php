<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Screens\AssembleCatalog;
use Sifrious\Molly\Screens\ScreenPlan;

beforeEach(function (): void {
    $root = sys_get_temp_dir().'/molly-assemble-'.bin2hex(random_bytes(6));
    File::ensureDirectoryExists($root);
    File::put($root.'/molly-screens.json', json_encode([
        'schema' => ScreenPlan::SCHEMA,
        'clock' => '2026-01-15T15:00:00Z',
        'states' => [['key' => 'empty', 'commands' => [['migrate']]]],
        'exclude' => [['uri' => 'api/*', 'reason' => 'Returns JSON.']],
    ]));
    $this->plan = ScreenPlan::load($root);
    File::deleteDirectory($root);
});

function screenRoute(string $id, string $uri, array $required = []): array
{
    return ['id' => $id, 'name' => $id, 'uri' => $uri, 'action' => 'Closure', 'middleware' => ['web'], 'parameters' => $required, 'required_parameters' => $required];
}

function screenVisit(string $screen, string $route, array $changes = []): array
{
    return [
        'screen' => $screen, 'route' => $route, 'state' => 'empty', 'persona' => 'owner', 'viewport' => 'desktop', 'url' => '/'.$route, 'final_url' => '/'.$route,
        'outcome' => 'captured', 'http_status' => 200, 'title' => 'Page', 'image_sha256' => str_repeat('a', 64), 'width' => 1440, 'height' => 1000, 'truncated' => false,
        'dom_sha256' => str_repeat('b', 64), 'views' => [$route], 'console_errors' => [], 'failed_requests' => [], 'repeat' => 'not_checked', 'error' => null, 'links_to' => [],
        ...$changes,
    ];
}

function assembleScreens(ScreenPlan $plan, array $routes, array $views, array $visits, bool $captured = true): array
{
    return (new AssembleCatalog)->handle(['captured' => $captured], $plan, ['routes' => $routes, 'views' => $views], $visits);
}

it('lists every route and view with the reason for each gap', function (): void {
    $catalog = assembleScreens($this->plan, [
        screenRoute('home', '/'),
        screenRoute('projects.show', 'projects/{project}', ['project']),
        screenRoute('api.users', 'api/users'),
        screenRoute('broken', 'broken'),
        screenRoute('moved', 'moved'),
    ], ['home' => 'resources/views/home.blade.php', 'orphan' => 'resources/views/orphan.blade.php'], [
        screenVisit('home', 'home', ['links_to' => ['projects.show', 'missing']]),
        screenVisit('broken', 'broken', ['outcome' => 'failed', 'http_status' => 500, 'error' => 'The app answered HTTP 500.', 'image_sha256' => str_repeat('c', 64)]),
        screenVisit('moved', 'moved', ['outcome' => 'redirects', 'final_url' => '/home', 'image_sha256' => null, 'views' => []]),
    ]);
    $screens = array_column($catalog['screens'], null, 'id');

    expect(array_map(fn (array $screen): string => $screen['status'], $screens))->toBe([
        'api.users' => 'excluded', 'broken' => 'failed', 'home' => 'captured', 'moved' => 'redirects', 'projects.show' => 'unreached',
        'view:home' => 'rendered', 'view:orphan' => 'unrendered',
    ])
        ->and($screens['api.users']['reason'])->toBe('Returns JSON.')
        ->and($screens['projects.show']['reason'])->toContain('It needs project')
        ->and($screens['projects.show']['linked_from'])->toBe(['home'])
        ->and($screens['home']['links_to'])->toBe(['projects.show'])
        ->and($screens['view:home']['linked_from'])->toBe(['home'])
        ->and($catalog['totals']['by_kind'])->toBe(['route' => 5, 'view' => 2]);
});

it('calls a screen partial when one state fails', function (): void {
    $catalog = assembleScreens($this->plan, [screenRoute('home', '/')], [], [
        screenVisit('home', 'home'),
        screenVisit('home', 'home', ['viewport' => 'mobile', 'outcome' => 'failed', 'error' => 'The app answered HTTP 500.']),
    ]);

    expect($catalog['screens'][0]['status'])->toBe('partial')
        ->and($catalog['screens'][0]['reason'])->toBe('1 of 2 captures failed. The app answered HTTP 500.');
});

it('gives a tab its own screen and the same bytes in any visit order', function (): void {
    $routes = [screenRoute('projects.show', 'projects/{project}', ['project'])];
    $visits = [screenVisit('projects.show', 'projects.show'), screenVisit('projects.show?section=code', 'projects.show')];
    $catalog = assembleScreens($this->plan, $routes, [], $visits);

    expect(array_column($catalog['screens'], 'variant', 'slug'))->toBe(['projects-show' => null, 'projects-show-section-code' => 'section=code'])
        ->and(json_encode(assembleScreens($this->plan, $routes, [], array_reverse($visits))))->toBe(json_encode($catalog));
});

it('does not claim a visit when only the routes were listed', function (): void {
    $catalog = assembleScreens($this->plan, [screenRoute('home', '/')], ['home' => 'resources/views/home.blade.php'], [], false);

    expect(array_column($catalog['screens'], 'reason'))->toBe(['No browser has visited this screen yet.', 'No browser has visited the app yet.']);
});
