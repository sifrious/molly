<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Console\WritesJson;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\JsonDocument;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Tests\TestCase;

require_once __DIR__.'/Support/SourceCode.php';

uses(TestCase::class);

arch('application actions do not depend on transport or presentation')
    ->expect('Sifrious\Molly\Actions')
    ->not->toUse([
        'Sifrious\Molly\Http',
        'Sifrious\Molly\Console',
        'Sifrious\Molly\Livewire',
        'Laravel\Prompts',
        'Livewire',
    ]);

arch('MCP tools never call the actions that record a human decision')
    ->expect('Sifrious\Molly\Mcp')
    ->not->toUse([
        'Sifrious\Molly\Actions\ApproveTask',
        'Sifrious\Molly\Actions\LockProtectedTest',
        'Sifrious\Molly\Actions\RecordPullRequestOpened',
        'Sifrious\Molly\Actions\RecordMerged',
        'Sifrious\Molly\Actions\PublishGitHubIssueStatus',
        'Sifrious\Molly\Actions\HandOffTask',
    ]);

arch('models do not depend on actions')
    ->expect('Sifrious\Molly\Models')
    ->not->toUse('Sifrious\Molly\Actions');

// The guide is a file that ships with Molly, and a plan has to read the same guide as the actions. With the questions
// passed in, every place that asks a plan for its next step, or whether it is complete, would get longer.
it('reads no configuration in a model, and asks the container only for the planning guide', function () {
    $asked = array_filter(mollySourceMatches('/\b(?:app|resolve|config)\([^)]*\)|\b(?:App|Config)::\w+/'), fn (string $file): bool => str_starts_with($file, 'Models/'), ARRAY_FILTER_USE_KEY);

    expect($asked)->toBe(['Models/Plan.php' => ['app(PlanningGuide::class)']]);
});

arch('the ticket graph is worked out without configuration, container or database')
    ->expect('Sifrious\Molly\Tickets\TicketGraph')
    ->toOnlyUse(['Sifrious\Molly\Tickets\LinearSnapshot']);

arch('what a run writes about itself is worked out without models, configuration, container or database')
    ->expect('Sifrious\Molly\Execution\RunRecord')
    ->toOnlyUse(['Sifrious\Molly\CodedMessage', 'Sifrious\Molly\Settings\RunSettings']);

// toOnlyUse does not see the functions of PHP itself.
arch('the ticket graph and what a run writes about itself are worked out without files, environment or clock')
    ->expect(['Sifrious\Molly\Tickets\TicketGraph', 'Sifrious\Molly\Execution\RunRecord'])
    ->not->toUse(['file', 'file_get_contents', 'fopen', 'getenv', 'time', 'microtime', 'date', 'DateTimeImmutable']);

arch('bundled measurements do not depend on task execution or agents')
    ->expect('Sifrious\Molly\Complexity')
    ->not->toUse([
        'Sifrious\Molly\Actions',
        'Sifrious\Molly\Agents',
        'Sifrious\Molly\Models',
        'Sifrious\Molly\Http',
        'Sifrious\Molly\Livewire',
    ]);

arch('structure measurements never call a model, a process or the network')
    ->expect('Sifrious\Molly\Complexity\Structure')
    ->not->toUse([
        'Laravel\Ai',
        'Illuminate\Http\Client',
        'Illuminate\Process',
        'Illuminate\Support\Facades\Http',
        'Illuminate\Support\Facades\Process',
        'Symfony\Component\Process',
        'exec',
        'passthru',
        'popen',
        'proc_open',
        'shell_exec',
        'system',
    ]);

arch('knowledge storage does not depend on agents or presentation')
    ->expect('Sifrious\Molly\Knowledge')
    ->not->toUse([
        'Sifrious\Molly\Agents',
        'Sifrious\Molly\Console',
        'Sifrious\Molly\Http',
        'Sifrious\Molly\Livewire',
        'Laravel\Mcp',
        'Laravel\Prompts',
        'Livewire',
    ]);

arch('classification adapters do not depend on transport or presentation')
    ->expect('Sifrious\Molly\Classification')
    ->not->toUse([
        'Sifrious\Molly\Http',
        'Sifrious\Molly\Console',
        'Sifrious\Molly\Livewire',
        'Laravel\Prompts',
        'Livewire',
    ]);

arch('cross-repository contracts do not depend on transport or presentation')
    ->expect('Sifrious\Molly\Contracts')
    ->not->toUse([
        'Sifrious\Molly\Actions',
        'Sifrious\Molly\Agents',
        'Sifrious\Molly\Console',
        'Sifrious\Molly\Http',
        'Sifrious\Molly\Livewire',
        'Sifrious\Molly\Models',
        'Laravel\Mcp',
        'Laravel\Prompts',
        'Livewire',
    ]);

arch('journal rendering stays free of filesystem and Eloquent access')
    ->expect('Sifrious\Molly\Journal\JournalRenderer')
    ->not->toUse([
        'Illuminate\Support\Facades\File',
        'Illuminate\Support\Facades\Storage',
        'Illuminate\Database',
        'Illuminate\Database\Eloquent',
        'Sifrious\Molly\Models',
        'Sifrious\Molly\Agents',
        'Sifrious\Molly\Http',
        'Sifrious\Molly\Console',
        'Sifrious\Molly\Livewire',
        'Laravel\Mcp',
        'Laravel\Prompts',
        'Livewire',
    ]);

arch('model fit decisions do not depend on transport, agents, or presentation')
    ->expect('Sifrious\Molly\ModelFit')
    ->not->toUse([
        'Sifrious\Molly\Actions',
        'Sifrious\Molly\Agents',
        'Sifrious\Molly\Console',
        'Sifrious\Molly\Http',
        'Sifrious\Molly\Livewire',
        'Illuminate\Support\Facades\Http',
        'Illuminate\Support\Facades\Process',
        'Laravel\Prompts',
        'Livewire',
    ]);

arch('console transport does not own run completion decisions')
    ->expect('Sifrious\Molly\Console')
    ->not->toUse(['Sifrious\Molly\Actions\DecideRunCompletion']);

arch('http transport does not own run completion decisions')
    ->expect('Sifrious\Molly\Http')
    ->not->toUse(['Sifrious\Molly\Actions\DecideRunCompletion']);

arch('livewire transport does not own run completion decisions')
    ->expect('Sifrious\Molly\Livewire')
    ->not->toUse(['Sifrious\Molly\Actions\DecideRunCompletion']);

arch('mcp transport does not own run completion decisions')
    ->expect('Sifrious\Molly\Mcp')
    ->not->toUse(['Sifrious\Molly\Actions\DecideRunCompletion']);

arch('mcp tools answer through the laravel/mcp transport, never the console output')
    ->expect('Sifrious\Molly\Mcp')
    ->not->toUse(['Illuminate\Console', 'Symfony\Component\Console', 'Laravel\Prompts']);

it('prints the JSON document of every command with --json through writeJson', function () {
    $checked = [];
    $bypassing = [];
    foreach (Artisan::all() as $name => $command) {
        $class = new ReflectionClass($command);
        if (! str_starts_with($class->getName(), 'Sifrious\\Molly\\') || ! $command->getNativeDefinition()->hasOption('json')) {
            continue;
        }
        $source = '';
        for ($type = $class; $type !== false && str_starts_with($type->getName(), 'Sifrious\\Molly\\'); $type = $type->getParentClass()) {
            $source .= file_get_contents($type->getFileName());
        }
        $checked[] = $name;
        if (! in_array(WritesJson::class, class_uses_recursive($command), true) || ! str_contains($source, '$this->writeJson(')) {
            $bypassing[] = $name;
        }
    }

    expect(count($checked))->toBeGreaterThan(55)
        ->and($bypassing)->toBe([]);
});

it('encodes JSON in console code only for writeJson and for output that is not a --json document', function () {
    $encoding = [];
    foreach ([...File::allFiles(dirname(__DIR__).'/src/Console'), ...File::allFiles(dirname(__DIR__).'/src/Complexity/Console')] as $file) {
        $count = substr_count($file->getContents(), 'json_encode(');
        if ($count > 0) {
            $encoding[str_replace(dirname(__DIR__).'/', '', $file->getPathname())] = $count;
        }
    }
    ksort($encoding);

    // Anything else would print a JSON document without writeJson, where an agent session rewrites it.
    expect($encoding)->toBe([
        'src/Console/MollyChatCommand.php' => 1, // the --mcp-config argument Amp receives
        'src/Console/MollyCheckCommand.php' => 1, // the check envelope, written to a file
        'src/Console/MollyPreflightCommand.php' => 2, // values in the table for people without --json
        'src/Console/MollySeamCommand.php' => 1, // a note for people without --json
        'src/Console/MollySettingsCommand.php' => 1, // a note for people without --json
        'src/Console/RunReport.php' => 1, // a value in the report for people
        'src/Console/WritesJson.php' => 1,
    ]);
});

it('reads the Linear relations of the ticket map in one place', function () {
    $readers = [];
    foreach (File::allFiles(dirname(__DIR__).'/src') as $file) {
        if (preg_match('/\bblockedBy\b/', $file->getContents()) === 1) {
            $readers[] = str_replace(dirname(__DIR__).'/', '', $file->getPathname());
        }
    }
    sort($readers);

    // ReadUpcomingTickets and ShowNeedsYouItem read another file, the project snapshot. Everything else asks TicketGraph.
    // The phone twins show the links that TicketGraph worked out, as the React pages do.
    expect($readers)->toBe([
        'src/Actions/ReadUpcomingTickets.php',
        'src/Actions/ShowNeedsYouItem.php',
        'src/Phone/Tickets/Selected.php',
        'src/Phone/Tickets/Show.php',
        'src/Tickets/TicketGraph.php',
    ]);
});

it('resolves collaborator-bearing actions from the Laravel container', function () {
    foreach ([CreateTask::class, VerifyChanges::class] as $action) {
        expect(app($action))->toBeInstanceOf($action);
    }
});

it('does not ban direct construction of contract values outside the container', function () {
    expect(DisplayStatus::Pending->value)->toBe('pending')
        ->and(LifecycleEventType::Created->value)->toBe('created')
        ->and(JsonDocument::encode(['schema' => 'test', 'ok' => true]))->toContain('"ok":true');
});
