<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Agents\AcceptanceWriter;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * M06.1 on the Bloom interface. A story submitted from the Tasks screen must reach molly:story,
 * the command that derives numbered acceptance criteria, and the screen must show the saved list.
 * molly:create saves a prompt as written and derives nothing.
 */

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-bloom-story-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/routes');
    File::put($this->workspace.'/routes/web.php', '<?php');
    commitGitWorkspace($this->workspace);
    config(['ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434'], 'molly.agent' => 'ollama']);
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
});

it('derives and saves the acceptance list when the Tasks screen submits the canonical story', function () {
    $screen = File::get(dirname(__DIR__, 2).'/bloom-plugin/Surfaces/Sources/MollySurfaces/Views/TasksScreen.swift');
    $found = preg_match('/\[\s*"molly:story"(.*?)\]/s', $screen, $call);

    expect($found)->toBe(1, 'The Tasks screen of the Bloom plugin never runs molly:story, so a story submitted there gets no derived acceptance criteria.');

    preg_match_all('/"--([a-z0-9-]+)/', $call[1], $options);
    expect($options[1])->toContain('json');
    expect($screen)->toContain('acceptance');

    $story = 'Build a minimal authentication page and Livewire counter. Guests see “Hello stranger” and cannot use the counter. Authenticated users see “Hello world” and can increment the counter. Login and logout must work.';
    $criteria = [
        'A guest who visits / sees "Hello stranger" and no counter button.',
        'A signed-in user who visits / sees "Hello world" and the counter at 0.',
        'A signed-in user who presses the increment button sees the counter go from 0 to 1.',
        'A guest who submits the sign-in form with a valid email and password is signed in and sees "Hello world".',
        'A guest who submits the sign-in form with a wrong password stays signed out and sees an error.',
        'A signed-in user who presses the logout button is signed out and sees "Hello stranger".',
        'A guest who calls the counter increment action directly is refused and the counter stays at 0.',
    ];
    AcceptanceWriter::fake([['criteria' => $criteria, 'files' => ['routes/web.php', 'resources/views/welcome.blade.php']]])->preventStrayPrompts();

    // The arguments the sheet builds: the literal call, then --workspace and --test as "--name=value".
    $parameters = ['story' => $story, '--workspace' => $this->workspace, '--test' => 'tests/Feature/HelloCounterTest.php'];
    foreach ($options[1] as $option) {
        $parameters['--'.$option] = true;
    }
    $exit = Artisan::call('molly:story', $parameters);
    $json = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);
    $task = Task::findOrFail($json['id']);

    expect($exit)->toBe(0)
        ->and($json['status'])->toBe('pending')
        ->and($json['acceptance']['criteria'])->toBe($criteria)
        ->and($json['acceptance']['text'])->toStartWith('1. '.$criteria[0])
        ->and($json['next'])->toHaveCount(3)
        ->and($task->source['story'])->toBe($story)
        ->and($task->source['acceptance']['criteria'])->toBe($criteria)
        ->and($task->source['acceptance']['provenance']['story_digest'])->toBe(hash('sha256', $story))
        ->and($task->test_path)->toBe('tests/Feature/HelloCounterTest.php');
});
