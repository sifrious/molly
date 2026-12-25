<?php

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\ShowNeedsYouItem;
use Sifrious\Molly\Models\Task;

uses(RefreshDatabase::class);

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-needs-you-isolation-'.bin2hex(random_bytes(6));
    File::ensureDirectoryExists($this->workspace);
    $this->task = Task::query()->create(['nickname' => 'greeting', 'prompt' => 'Say hello', 'workspace' => $this->workspace, 'paths' => ['app/Greeting.php'], 'test_path' => 'tests/GreetingTest.php', 'status' => 'completed']);
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
});

it('says how Pest ran, in the sentence of its isolation', function (array $verification, string $sentence) {
    $this->task->runs()->create(['prompt' => 'Say hello', 'workspace' => $this->workspace, 'status' => 'completed', 'report' => ['verification' => $verification]]);

    $facts = app(ShowNeedsYouItem::class)->handle(['kind' => 'task', 'id' => $this->task->id])['facts'];

    expect($facts)->toContain(['name' => 'Pest', 'value' => $sentence])
        ->and(json_encode($facts))->not->toContain('Landlock', 'container');
})->with([
    'without isolation' => [['status' => 'passed', 'isolation' => 'none'], "Pest passed without isolation: the code ran with your user's permissions."],
    'a run from before the isolation was recorded' => [['status' => 'failed'], 'Pest failed. Whether it was isolated is not recorded.'],
]);

it('says that Pest ran in a container', function () {
    $this->task->runs()->create(['prompt' => 'Say hello', 'workspace' => $this->workspace, 'status' => 'completed', 'report' => ['verification' => ['status' => 'passed', 'isolation' => 'container']]]);

    expect(app(ShowNeedsYouItem::class)->handle(['kind' => 'task', 'id' => $this->task->id])['facts'])
        ->toContain(['name' => 'Pest', 'value' => 'Pest passed in a Linux container, with Landlock inside.']);
});

it('says nothing about Pest before a run', function () {
    expect(array_column(app(ShowNeedsYouItem::class)->handle(['kind' => 'task', 'id' => $this->task->id])['facts'], 'name'))->not->toContain('Pest');
});
