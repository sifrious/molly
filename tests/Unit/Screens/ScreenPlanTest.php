<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Screens\ScreenPlan;

beforeEach(function (): void {
    $this->root = sys_get_temp_dir().'/molly-plan-'.bin2hex(random_bytes(6));
    File::ensureDirectoryExists($this->root);
});

afterEach(fn () => File::deleteDirectory($this->root));

function writeScreenPlan(string $root, array $changes = []): void
{
    File::put($root.'/molly-screens.json', json_encode([
        'schema' => ScreenPlan::SCHEMA,
        'clock' => '2026-01-15T15:00:00Z',
        'states' => [['key' => 'empty', 'commands' => [['migrate:fresh', '--force']]]],
        ...$changes,
    ]));
}

it('falls back to a migrated and seeded state when the project has no plan', function (): void {
    $plan = ScreenPlan::load($this->root);

    expect($plan->isDefault)->toBeTrue()
        ->and(array_column($plan->states, 'key'))->toBe(['seeded'])
        ->and(array_column($plan->viewports, 'key'))->toBe(['desktop', 'mobile']);
});

it('gives the same digest for the same plan and another for a changed one', function (): void {
    writeScreenPlan($this->root);
    $first = ScreenPlan::load($this->root)->sha256;
    expect(ScreenPlan::load($this->root)->sha256)->toBe($first);

    writeScreenPlan($this->root, ['clock' => '2026-01-16T15:00:00Z']);
    expect(ScreenPlan::load($this->root)->sha256)->not->toBe($first);
});

it('refuses a plan it cannot run safely or repeat', function (array $changes, string $message): void {
    writeScreenPlan($this->root, $changes);

    expect(fn () => ScreenPlan::load($this->root))->toThrow(RuntimeException::class, $message);
})->with([
    'another schema' => [['schema' => 'other/1'], '"schema" must be'],
    'a clock without a zone' => [['clock' => '2026-01-15 15:00'], '"clock" must be a UTC time'],
    'its own database' => [['environment' => ['DB_CONNECTION' => 'pgsql']], 'cannot set DB_CONNECTION'],
    'its own probe settings' => [['environment' => ['MOLLY_SCREEN_CLOCK' => 'x']], 'cannot set MOLLY_SCREEN_CLOCK'],
    'a state without commands' => [['states' => [['key' => 'empty']]], 'has no "commands"'],
    'a repeated state' => [['states' => array_fill(0, 2, ['key' => 'a', 'commands' => [['migrate']]])], 'listed twice'],
    'an unknown viewport' => [['states' => [['key' => 'a', 'commands' => [['migrate']], 'viewports' => ['watch']]]], 'names the viewport "watch"'],
    'an exclusion without a reason' => [['exclude' => [['uri' => 'api/*']]], 'needs a "route" or "uri" pattern and a "reason"'],
    'a state key with a path in it' => [['states' => [['key' => '../x', 'commands' => [['migrate']]]]], 'lowercase letters'],
]);
