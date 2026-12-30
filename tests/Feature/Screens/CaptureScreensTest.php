<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\BootstrapProjectKnowledgeGraphs;
use Sifrious\Molly\Actions\CaptureScreens;
use Sifrious\Molly\Actions\IndexScreenGraph;
use Sifrious\Molly\Knowledge\Graph;
use Sifrious\Molly\Knowledge\GraphQuery;

beforeEach(function (): void {
    $this->workspace = laravelScreenWorkspace();
    config(['molly.knowledge.database' => $this->workspace.'/.molly/knowledge.sqlite']);
});

afterEach(fn () => File::deleteDirectory($this->workspace));

function laravelScreenWorkspace(): string
{
    $skeleton = dirname(__DIR__, 3).'/vendor/orchestra/testbench-core/laravel';
    $workspace = realpath(sys_get_temp_dir()).'/molly-screen-app-'.bin2hex(random_bytes(6));
    foreach (['app', 'bootstrap/cache', 'config', 'database/migrations', 'database/seeders', 'public', 'resources/views/components', 'routes', 'vendor/composer', 'vendor/laravel'] as $directory) {
        File::ensureDirectoryExists($workspace.'/'.$directory);
    }
    foreach (File::files($skeleton.'/config') as $file) {
        File::copy($file->getPathname(), $workspace.'/config/'.$file->getFilename());
    }
    $vendor = dirname(__DIR__, 3).'/vendor';
    symlink($vendor.'/laravel/framework', $workspace.'/vendor/laravel/framework');
    File::put($workspace.'/vendor/autoload.php', '<?php $loader = require '.var_export($vendor.'/autoload.php', true).'; $loader->addPsr4("App\\\\", dirname(__DIR__)."/app"); return $loader;');
    File::put($workspace.'/vendor/composer/installed.json', '{"packages": []}');
    File::put($workspace.'/composer.json', '{"require": {"laravel/framework": "^13.0"}, "autoload": {"psr-4": {"App\\\\": "app/"}}}');
    File::put($workspace.'/composer.lock', json_encode(['packages' => [['name' => 'laravel/framework', 'version' => 'v13.0.0']], 'packages-dev' => []]));
    File::put($workspace.'/.env', "APP_NAME=secret-from-env\n");
    File::put($workspace.'/.gitignore', ".env\n.molly/knowledge.sqlite*\n");
    File::put($workspace.'/artisan', <<<'PHP'
        #!/usr/bin/env php
        <?php
        define('LARAVEL_START', microtime(true));
        require __DIR__.'/vendor/autoload.php';
        exit((require __DIR__.'/bootstrap/app.php')->handleCommand(new Symfony\Component\Console\Input\ArgvInput));
        PHP);
    File::put($workspace.'/bootstrap/app.php', "<?php return Illuminate\\Foundation\\Application::configure(basePath: dirname(__DIR__))->withRouting(web: __DIR__.'/../routes/web.php')->withMiddleware()->withExceptions()->create();");
    File::put($workspace.'/public/index.php', "<?php require __DIR__.'/../vendor/autoload.php'; (require __DIR__.'/../bootstrap/app.php')->handleRequest(Illuminate\\Http\\Request::capture());");
    File::put($workspace.'/routes/web.php', "<?php use Illuminate\\Support\\Facades\\Route; Route::view('/', 'home')->name('home'); Route::view('/projects/{project}', 'project')->name('projects.show'); Route::get('/data', fn () => ['ok' => true])->name('data'); Route::get('/broken', fn () => throw new RuntimeException('No widget is set up.'))->name('broken'); Route::get('/slow', function () { usleep(700000); return response('Ready', 200, ['Content-Type' => 'text/plain']); })->name('slow'); Route::get('/people', [App\\Http\\Controllers\\PeopleController::class, 'index'])->name('people');");
    File::ensureDirectoryExists($workspace.'/app/Http/Controllers');
    File::ensureDirectoryExists($workspace.'/app/Models');
    File::put($workspace.'/database/migrations/2026_01_01_000000_create_people.php', "<?php return new class extends Illuminate\\Database\\Migrations\\Migration { public function up(): void { Illuminate\\Support\\Facades\\Schema::create('people', fn (\$table) => \$table->id()); } };");
    File::put($workspace.'/app/Models/Person.php', '<?php namespace App\Models; class Person extends \Illuminate\Database\Eloquent\Model {}');
    File::put($workspace.'/app/Http/Controllers/PeopleController.php', '<?php namespace App\Http\Controllers; class PeopleController { public function index() { return view("people", ["people" => \App\Models\Person::all()]); } }');
    File::put($workspace.'/resources/views/people.blade.php', '<html><body>{{ $people->count() }} people<script>fetch("/slow").then((response) => response.text()).then((text) => { document.title = text; });</script></body></html>');
    File::put($workspace.'/resources/views/home.blade.php', '<html><head><title>Home</title></head><body><x-card /><a href="/projects/1">Project</a><a href="/broken">Broken</a><a href="/people">People</a>{{ now() }} {{ Str::uuid() }} {{ config("app.name") }}<i data-back="{{ urlencode(url("/")) }}"></i></body></html>');
    File::put($workspace.'/resources/views/project.blade.php', '<html><body>Project</body></html>');
    File::put($workspace.'/resources/views/components/card.blade.php', '<b>Card</b>');
    File::put($workspace.'/molly-screens.json', json_encode([
        'schema' => 'molly.screen-plan/1',
        'clock' => '2026-01-15T15:00:00Z',
        'viewports' => [['key' => 'desktop', 'width' => 800, 'height' => 600]],
        'states' => [['key' => 'empty', 'commands' => [['migrate:fresh', '--force']]]],
        'exclude' => [['uri' => 'storage/*', 'reason' => 'Sends a file.']],
    ]));
    commitGitWorkspace($workspace);

    return $workspace;
}

function screenGraph(string $workspace, string $concept): array
{
    return array_map(fn (array $node): string => $node['type'].':'.$node['key'], app(Graph::class)->query(new GraphQuery(IndexScreenGraph::NAMESPACE, IndexScreenGraph::version($workspace), $concept, 1, 40))->nodes);
}

it('lists routes and views into the catalogue and graph without a browser', function (): void {
    $before = trim(shell_exec('git -C '.escapeshellarg($this->workspace).' status --short') ?? '');
    $result = app(CaptureScreens::class)->handle($this->workspace, ['browser' => false]);
    $screens = array_column(json_decode(File::get($result['catalog_path']), true)['screens'], 'status', 'id');

    expect($result['status'])->toBe('listed')
        ->and($result['captured'])->toBeFalse()
        ->and($screens)->toMatchArray(['home' => 'unreached', 'projects.show' => 'unreached', 'view:home' => 'unrendered', 'view:components.card' => 'unrendered'])
        ->and(screenGraph($this->workspace, 'home'))->toContain('view:home', 'view:components.card')
        ->and(trim(shell_exec('git -C '.escapeshellarg($this->workspace).' status --short') ?? ''))->toBe($before)
        ->and(is_dir($this->workspace.'/.molly/screens/work'))->toBeFalse();
});

it('lists the screens when the project is ingested', function (): void {
    putenv('MOLLY_HOME='.$this->workspace.'/.molly/home');
    try {
        $units = array_column(app(BootstrapProjectKnowledgeGraphs::class)->handle($this->workspace)['units'], null, 'id');
    } finally {
        putenv('MOLLY_HOME');
    }

    expect($units['screens:workspace']['status'])->toBe('ready', (string) $units['screens:workspace']['error'])
        ->and($units['screens:workspace']['counts']['nodes'])->toBeGreaterThan(0)
        ->and(screenGraph($this->workspace, 'home'))->toContain('view:home');
});

it('does nothing when the source and plan are unchanged', function (): void {
    app(CaptureScreens::class)->handle($this->workspace, ['browser' => false]);

    expect(app(CaptureScreens::class)->handle($this->workspace, ['browser' => false])['status'])->toBe('unchanged');

    File::append($this->workspace.'/routes/web.php', " Route::view('/more', 'home')->name('more');");
    $changed = app(CaptureScreens::class)->handle($this->workspace, ['browser' => false]);
    expect($changed['status'])->toBe('listed')
        ->and(array_column(json_decode(File::get($changed['catalog_path']), true)['screens'], 'id'))->toContain('more');
});

it('records the branch and takes a new branch name without listing again', function (): void {
    $git = 'git -C '.escapeshellarg($this->workspace).' ';
    $source = fn (array $result): array => json_decode(File::get($result['catalog_path']), true)['source'];
    shell_exec($git.'checkout -q -b first');
    $first = app(CaptureScreens::class)->handle($this->workspace, ['browser' => false]);
    expect($source($first)['branch'])->toBe('first');

    shell_exec($git.'checkout -q -b second');
    $second = app(CaptureScreens::class)->handle($this->workspace, ['browser' => false]);
    expect($second['status'])->toBe('unchanged')
        ->and($second['run_id'])->toBe($first['run_id'])
        ->and($source($second)['branch'])->toBe('second');

    shell_exec($git.'checkout -q --detach');
    expect($source(app(CaptureScreens::class)->handle($this->workspace, ['browser' => false]))['branch'])->toBeNull();
});

it('gives each file the hash Git gives it, changed or not', function (): void {
    $blob = fn (string $path): string => trim((string) shell_exec('git -C '.escapeshellarg($this->workspace).' rev-parse HEAD:'.$path));
    File::append($this->workspace.'/resources/views/project.blade.php', 'changed');
    $result = app(CaptureScreens::class)->handle($this->workspace, ['browser' => false]);
    $files = array_column(json_decode(File::get($result['catalog_path']), true)['files'], 'blob', 'path');

    expect($files['resources/views/home.blade.php'])->toBe($blob('resources/views/home.blade.php'))
        ->and($files['resources/views/project.blade.php'])->toMatch('/\A[0-9a-f]{40}\z/')->not->toBe($blob('resources/views/project.blade.php'));
});

it('stops before the first command when the app would open its own database', function (): void {
    File::put($this->workspace.'/config/database.php', "<?php return ['default' => 'mine', 'connections' => ['mine' => ['driver' => 'sqlite', 'database' => '/tmp/mine.sqlite']]];");

    expect(fn () => app(CaptureScreens::class)->handle($this->workspace, ['browser' => false]))
        ->toThrow(RuntimeException::class, 'SCREEN_DATABASE_NOT_PRIVATE');
});

it('stops molly:screens with SCREEN_PORT_BUSY and exit 1 before a browser starts when its port is taken', function (): void {
    // M03.3. The check runs in PHP, so the runner folder needs only its ready file: no Chromium.
    $home = $this->workspace.'/.molly/home';
    $runner = $home.'/screen-runner/'.substr((string) hash_file('sha256', dirname(__DIR__, 3).'/resources/screens/runner/package-lock.json'), 0, 16);
    File::ensureDirectoryExists($runner);
    File::put($runner.'/ready', '');
    $held = stream_socket_server('tcp://127.0.0.1:0');
    $port = (int) substr(strrchr((string) stream_socket_get_name($held, false), ':'), 1);
    putenv('MOLLY_HOME='.$home);

    try {
        $exit = Artisan::call('molly:screens', ['--workspace' => $this->workspace, '--port' => $port, '--fresh' => true]);
        $output = Artisan::output();
        $jsonExit = Artisan::call('molly:screens', ['--workspace' => $this->workspace, '--port' => $port, '--fresh' => true, '--json' => true]);
        $document = json_decode(Artisan::output(), true);
    } finally {
        putenv('MOLLY_HOME');
        fclose($held);
    }

    expect($exit)->toBe(1)
        ->and($output)->toContain('SCREEN_PORT_BUSY: Another program holds 127.0.0.1:'.$port.'.')
        ->and($output)->toContain('--port')
        ->and($output)->not->toContain('SCREEN_VISIT_STOPPED')
        ->and($jsonExit)->toBe(1)
        ->and($document['status'])->toBe('error')
        ->and($document['error'])->toStartWith('SCREEN_PORT_BUSY: Another program holds 127.0.0.1:'.$port.'.')
        ->and(glob($runner.'/capture-*.mjs'))->toBe([])
        ->and(is_file($this->workspace.'/.molly/screens/catalog.json'))->toBeFalse();
});

it('photographs the same bytes twice, follows links, and keeps the env file closed', function (): void {
    $home = getenv('MOLLY_SCREEN_TEST_HOME');
    if ($home === false) {
        $this->markTestSkipped('Set MOLLY_SCREEN_TEST_HOME to a MOLLY_HOME where molly:screens-install has run.');
    }
    putenv('MOLLY_HOME='.$home);
    try {
        $held = stream_socket_server('tcp://127.0.0.1:48099');
        expect(fn () => app(CaptureScreens::class)->handle($this->workspace, ['fresh' => true, 'port' => 48099]))->toThrow(RuntimeException::class, 'SCREEN_PORT_BUSY');
        fclose($held);
        $options = ['fresh' => true, 'port' => 48100];
        $first = app(CaptureScreens::class)->handle($this->workspace, $options);
        $bytes = File::get($first['catalog_path']);
        app(CaptureScreens::class)->handle($this->workspace, [...$options, 'port' => 48200]);
        $screens = array_column(json_decode($bytes, true)['screens'], null, 'id');

        expect(File::get($first['catalog_path']))->toBe($bytes)
            ->and($screens['home']['reason'])->toBeNull()
            ->and($screens['home']['status'])->toBe('captured')
            ->and(array_map(fn (array $used): array => [$used['role'] => array_map(fn (int $file): string => json_decode($bytes, true)['files'][$file]['path'], $used['files'])], $screens['people']['captures'][0]['files']))->toBe([
                ['class' => ['app/Models/Person.php']],
                ['controller' => ['app/Http/Controllers/PeopleController.php']],
                ['view' => ['resources/views/people.blade.php']],
            ])
            ->and($screens['people']['captures'][0]['tables'])->toBe(['people'])
            ->and($screens['people']['captures'][0]['title'])->toBe('Ready')
            ->and($screens['home']['captures'][0]['tables'])->toBe([])
            ->and($screens['home']['views'])->toBe(['components.card', 'home'])
            ->and($screens['projects.show']['captures'][0]['url'])->toBe('/projects/1')
            ->and($screens['projects.show']['linked_from'])->toBe(['home'])
            ->and($screens['broken']['status'])->toBe('failed')
            ->and($screens['broken']['reason'])->toBe('The app answered HTTP 500. RuntimeException at ./routes/web.php:1: No widget is set up.')
            ->and($screens['data']['status'])->toBe('not_html')
            ->and(screenGraph($this->workspace, 'projects.show'))->toContain('state:empty', 'screen:home');
    } finally {
        putenv('MOLLY_HOME');
    }
});
