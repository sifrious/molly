<?php

namespace Sifrious\Molly\Tests;

use Flux\FluxServiceProvider;
use Illuminate\Filesystem\Filesystem;
use Illuminate\Support\Facades\Http;
use Inertia\ServiceProvider as InertiaServiceProvider;
use Laravel\Ai\AiServiceProvider;
use Laravel\Mcp\Server\McpServiceProvider;
use Livewire\LivewireServiceProvider;
use Orchestra\Testbench\TestCase as Orchestra;
use Sifrious\Molly\MollyServiceProvider;

abstract class TestCase extends Orchestra
{
    private string $testMollyHome;

    /** @var array<string, array{process: string|false, env: bool, envValue: mixed, server: bool, serverValue: mixed}> */
    private array $testModelEnv = [];

    private const TEST_MODEL_ENV = [
        'MOLLY_AGENT' => 'null',
        'MOLLY_LOCAL_MODEL' => 'null',
        'OLLAMA_URL' => 'http://localhost:11434',
    ];

    protected function setUp(): void
    {
        // A run reads the settings file in the Molly home. Each test case gets an empty home, so it sees
        // neither the settings of the person running it nor those another test case saved.
        $this->testMollyHome = sys_get_temp_dir().'/molly-test-home-'.bin2hex(random_bytes(8));
        putenv('MOLLY_HOME='.$this->testMollyHome);
        // Symfony hands $_ENV to the processes a test starts. It drops a variable that only putenv() set.
        $_ENV['MOLLY_HOME'] = $this->testMollyHome;
        // PHPUnit does not overwrite $_SERVER, which Laravel also reads.
        foreach (self::TEST_MODEL_ENV as $key => $value) {
            $this->testModelEnv[$key] = [
                'process' => getenv($key),
                'env' => array_key_exists($key, $_ENV),
                'envValue' => $_ENV[$key] ?? null,
                'server' => array_key_exists($key, $_SERVER),
                'serverValue' => $_SERVER[$key] ?? null,
            ];
            putenv($key.'='.$value);
            $_ENV[$key] = $_SERVER[$key] = $value;
        }

        parent::setUp();

        Http::preventStrayRequests();
    }

    protected function tearDown(): void
    {
        parent::tearDown();

        foreach ($this->testModelEnv as $key => $saved) {
            putenv($saved['process'] === false ? $key : $key.'='.$saved['process']);
            if ($saved['env']) {
                $_ENV[$key] = $saved['envValue'];
            } else {
                unset($_ENV[$key]);
            }
            if ($saved['server']) {
                $_SERVER[$key] = $saved['serverValue'];
            } else {
                unset($_SERVER[$key]);
            }
        }

        putenv('MOLLY_HOME');
        unset($_ENV['MOLLY_HOME']);
        (new Filesystem)->deleteDirectory($this->testMollyHome);
    }

    protected function getPackageProviders($app): array
    {
        return [LivewireServiceProvider::class, FluxServiceProvider::class, AiServiceProvider::class, McpServiceProvider::class, InertiaServiceProvider::class, MollyServiceProvider::class];
    }

    protected function defineEnvironment($app): void
    {
        $app['config']->set('database.default', 'sqlite');
        $app['config']->set('database.connections.sqlite.database', ':memory:');
        $app['config']->set('molly.model', 'local-test-model');
        $app['config']->set('molly.parallel_checks', false);
        $app['config']->set('molly.sandbox.allow_unsafe', true);
        $app['config']->set('molly.runs.paths', __DIR__.'/Fixtures/LoopRuns/none');
        // The decisions log of molly-gate in the home of the person running the tests is never read.
        $app['config']->set('molly.gate.home', __DIR__.'/Fixtures/gate/none');
        $app['config']->set('molly.tickets.project', __DIR__.'/Fixtures/LinearProject/missing.json');
        $app['config']->set('molly.hub', ['settings' => __DIR__.'/Fixtures/needs-you/missing', 'url' => null, 'token' => null, 'timeout' => 3, 'retry_seconds' => 300]);
    }

    protected function defineDatabaseMigrations(): void
    {
        $this->loadMigrationsFrom(__DIR__.'/../database/migrations');
    }
}
