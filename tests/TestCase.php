<?php

namespace Sifrious\Molly\Tests;

use Flux\FluxServiceProvider;
use Illuminate\Filesystem\Filesystem;
use Illuminate\Support\Facades\Http;
use Laravel\Ai\AiServiceProvider;
use Laravel\Mcp\Server\McpServiceProvider;
use Livewire\LivewireServiceProvider;
use Orchestra\Testbench\TestCase as Orchestra;
use Sifrious\Molly\MollyServiceProvider;

abstract class TestCase extends Orchestra
{
    /** The Molly home this test case made, when the process had none. */
    private ?string $ownMollyHome = null;

    protected function setUp(): void
    {
        // A run reads the machine's settings file, so a test never sees the one of the person running it.
        if (getenv('MOLLY_HOME') === false) {
            $this->ownMollyHome = sys_get_temp_dir().'/molly-test-home-'.bin2hex(random_bytes(8));
            putenv('MOLLY_HOME='.$this->ownMollyHome);
            // Symfony hands $_ENV to the processes a test starts. It drops a variable that only putenv() set.
            $_ENV['MOLLY_HOME'] = $this->ownMollyHome;
        }
        parent::setUp();

        Http::preventStrayRequests();
    }

    protected function tearDown(): void
    {
        parent::tearDown();

        if ($this->ownMollyHome !== null) {
            putenv('MOLLY_HOME');
            unset($_ENV['MOLLY_HOME']);
            (new Filesystem)->deleteDirectory($this->ownMollyHome);
        }
    }

    protected function getPackageProviders($app): array
    {
        return [LivewireServiceProvider::class, FluxServiceProvider::class, AiServiceProvider::class, McpServiceProvider::class, MollyServiceProvider::class];
    }

    protected function defineEnvironment($app): void
    {
        $app['config']->set('database.default', 'sqlite');
        $app['config']->set('database.connections.sqlite.database', ':memory:');
        $app['config']->set('molly.model', 'local-test-model');
        $app['config']->set('molly.parallel_checks', false);
        $app['config']->set('molly.sandbox.allow_unsafe', true);
    }

    protected function defineDatabaseMigrations(): void
    {
        $this->loadMigrationsFrom(__DIR__.'/../database/migrations');
    }
}
