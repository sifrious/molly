<?php

use Composer\InstalledVersions;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;

it('calls the screens unit stale only after a commit lands on the bootstrapped graphs', function (): void {
    $home = sys_get_temp_dir().'/molly-home-'.Str::uuid();
    $project = sys_get_temp_dir().'/molly-screens-fresh-'.Str::uuid();
    File::ensureDirectoryExists($home);
    File::ensureDirectoryExists($project);
    putenv('MOLLY_HOME='.$home);
    $_ENV['MOLLY_HOME'] = $home;
    config()->set('molly.knowledge.database', $project.'/.molly/knowledge.sqlite');

    try {
        $laravel = ltrim((string) InstalledVersions::getPrettyVersion('laravel/framework'), 'v');
        File::put($project.'/artisan', "#!/usr/bin/env php\n<?php\n");
        File::put($project.'/composer.json', json_encode(['require' => ['laravel/framework' => '*']]));
        File::put($project.'/composer.lock', json_encode([
            'packages' => [['name' => 'laravel/framework', 'version' => 'v'.$laravel]],
            'packages-dev' => [],
        ], JSON_PRETTY_PRINT));
        $git = fn (array $arguments): string => trim(Process::path($project)->run(['git', '-c', 'user.name=Molly Test', '-c', 'user.email=molly@example.test', ...$arguments])->throw()->output());
        $status = function () use ($project): array {
            $exit = Artisan::call('molly:status', ['--workspace' => $project, '--json' => true]);

            return [$exit, json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)['graphs']];
        };
        $git(['init', '-q']);
        $git(['add', '-A']);
        $git(['commit', '-qm', 'Start']);
        $head = $git(['rev-parse', 'HEAD']);

        expect(Artisan::call('molly:graphs-bootstrap', ['path' => $project, '--json' => true]))->toBe(0);

        // molly:graphs-bootstrap adds this unit to a project that can run Artisan
        // (BootstrapProjectKnowledgeGraphs::bootstrapScreens). This project cannot, so the
        // test records the unit with the same fields and the same revision and lock stamp.
        $path = $project.'/.molly/graphs/manifest.json';
        $manifest = json_decode(File::get($path), true, flags: JSON_THROW_ON_ERROR);
        $manifest['units'][] = [
            'id' => 'screens:workspace',
            'package' => 'screens',
            'namespace' => 'screens',
            'exact_version' => 'workspace',
            'graph_version_key' => '0e93922d788d',
            'status' => 'ready',
            'source' => 'built',
            'error' => null,
            'schema_version' => 1,
            'ingested_at' => gmdate('c'),
            'counts' => ['sources' => 1, 'nodes' => 99, 'edges' => 51],
            'captured' => false,
            'revision' => $head,
            'lock_hash' => hash_file('sha256', $project.'/composer.lock'),
        ];
        File::put($path, json_encode($manifest, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES));

        [$exit, $graphs] = $status();
        expect($exit)->toBe(0)
            ->and($graphs['reasons'])->toBe([])
            ->and($graphs['status'])->toBe('fresh')
            ->and($graphs['stale'])->toBeFalse()
            ->and(collect($graphs['units'])->pluck('id')->all())->toContain('screens:workspace');

        File::put($project.'/Greeter.php', "<?php\n");
        $git(['add', '-A']);
        $git(['commit', '-qm', 'Add Greeter after bootstrap']);

        [$exit, $graphs] = $status();
        expect($exit)->toBe(0)
            ->and($graphs['status'])->toBe('stale')
            ->and($graphs['stale'])->toBeTrue()
            ->and($graphs['reasons'])->toBe(['revision_changed'])
            ->and($graphs['current']['revision'])->toBe($git(['rev-parse', 'HEAD']))
            ->and($graphs['fix'])->toBe('php artisan molly:graphs-bootstrap');
        foreach ($graphs['units'] as $unit) {
            expect($unit['reasons'])->toBe(['revision_changed'])
                ->and($unit['recorded']['revision'])->toBe($head);
        }
    } finally {
        File::deleteDirectory($project);
        File::deleteDirectory($home);
        putenv('MOLLY_HOME');
        unset($_ENV['MOLLY_HOME']);
    }
});
