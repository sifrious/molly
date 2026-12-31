<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;

/*
 * The Bloom plugin runs `php artisan molly:… --json` with literal argument arrays.
 * Every command and option it names must exist in this CLI.
 */

/** @return list<array{file: string, command: string, options: list<string>}> */
function bloomPluginArtisanCalls(): array
{
    $calls = [];
    foreach (File::allFiles(dirname(__DIR__, 2).'/bloom-plugin/Surfaces/Sources') as $file) {
        if ($file->getExtension() !== 'swift') {
            continue;
        }
        preg_match_all('/\[\s*"(molly:[a-z0-9:-]+)"(.*?)\]/s', $file->getContents(), $matches, PREG_SET_ORDER);
        foreach ($matches as $match) {
            preg_match_all('/"--([a-z0-9-]+)/', $match[2], $options);
            $calls[] = ['file' => $file->getFilename(), 'command' => $match[1], 'options' => $options[1]];
        }
    }

    return $calls;
}

it('only calls Artisan commands and options that exist', function (): void {
    $calls = bloomPluginArtisanCalls();
    $commands = Artisan::all();

    expect($calls)->not->toBeEmpty();
    foreach ($calls as $call) {
        expect($commands)->toHaveKey($call['command']);
        $definition = $commands[$call['command']]->getDefinition();
        foreach ($call['options'] as $option) {
            expect($definition->hasOption($option))->toBeTrue("{$call['file']} passes --{$option} to {$call['command']}, which does not define it");
        }
    }
});

it('keeps the glossary screen read-only', function (): void {
    $glossaryCalls = array_filter(bloomPluginArtisanCalls(), fn (array $call): bool => $call['command'] === 'molly:glossary');

    expect($glossaryCalls)->not->toBeEmpty();
    foreach ($glossaryCalls as $call) {
        expect($call['options'])->toBe(['json']);
    }
});

/** @return array<string, list<string>> the actions Laravel injects into handle() of each command, by command name */
function bloomPluginActionTrace(): array
{
    $trace = [];
    foreach (array_unique(array_column(bloomPluginArtisanCalls(), 'command')) as $name) {
        $actions = [];
        foreach ((new ReflectionMethod(Artisan::all()[$name], 'handle'))->getParameters() as $parameter) {
            $type = (string) $parameter->getType();
            if (str_starts_with($type, 'Sifrious\\Molly\\Actions\\')) {
                $actions[] = class_basename($type);
            }
        }
        sort($actions);
        $trace[$name] = $actions;
    }
    ksort($trace);

    return $trace;
}

// M05.2. The plugin has no PHP of its own, so the actions behind a Bloom button are the actions of the command it runs.
it('reaches the same actions from Bloom as from the terminal', function (): void {
    expect(bloomPluginActionTrace())->toBe([
        'molly:approve' => ['ApproveTask'],
        'molly:create' => ['CreateTask'],
        'molly:glossary' => [], // renders the journal glossary
        'molly:graphs-bootstrap' => ['BootstrapProjectKnowledgeGraphs'],
        'molly:host-observe' => [], // acceptance evidence, not part of the workflow
        'molly:inspect' => ['InspectRun', 'InspectTaskChain', 'ListConversations', 'ShowConversation'],
        'molly:project-init' => ['InitializeMollyInExistingProject'],
        'molly:project-new' => ['CreateMollyProject'],
        'molly:project:query' => ['QueryProjectGraph'],
        'molly:providers' => [], // reads MOLLY_PROVIDERS
        'molly:receipt' => [], // reads the receipt files of a run
        'molly:retry' => ['RetryTask'],
        'molly:settings' => ['GetMollySettings'],
        'molly:settings-set' => ['UpdateMollySettings'],
        'molly:start' => ['StartTask'],
        'molly:status' => ['ShowRuntimeStatus'],
        'molly:stop' => ['StopTask'],
        'molly:story' => ['CreateTaskFromStory'],
        'molly:task' => ['InspectTask', 'ReadTaskAttempts', 'ShowTask'],
        'molly:tasks' => ['ListTasks'],
        'molly:usage' => ['GetProviderUsage'],
        'molly:worker' => ['ManageWorker'],
    ]);
});

it('resolves every action of the trace as the class the terminal gets', function (): void {
    $actions = array_unique(array_merge(...array_values(bloomPluginActionTrace())));

    expect($actions)->not->toBeEmpty();
    foreach ($actions as $action) {
        $class = 'Sifrious\\Molly\\Actions\\'.$action;
        expect(get_class(app($class)))->toBe($class);
    }
});

it('starts PHP for Molly in one place, and only to run Artisan', function (): void {
    $starting = [];
    foreach (File::allFiles(dirname(__DIR__, 2).'/bloom-plugin/Surfaces/Sources') as $file) {
        if (preg_match('/"(?:php|artisan)"|\.php\b/', $file->getContents()) === 1) {
            $starting[] = $file->getFilename();
        }
    }

    // A second file that starts PHP could run a script that skips the commands, and the actions behind them.
    expect($starting)->toBe(['MollyCommand.swift']);
});

it('leaves the task changes of the prompt workflow to the actions', function (string $command): void {
    $source = php_strip_whitespace((new ReflectionClass(Artisan::all()[$command]))->getFileName());

    expect($source)->not->toMatch('/->(?:save|update|delete|forceFill)\(|::(?:create|query|where|find\w*)\(|\bDB::/');
})->with(['molly:create', 'molly:start', 'molly:stop', 'molly:retry', 'molly:approve']);
