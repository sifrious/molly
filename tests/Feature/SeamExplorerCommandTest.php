<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\AcknowledgeSeamHandoff;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\CreateSeamPlan;
use Sifrious\Molly\Actions\ExecuteSeamStep;
use Sifrious\Molly\Actions\InspectSeamRun;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\RequestSeamStep;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Actions\WriteSeamTests;
use Sifrious\Molly\Console\SeamExplorerScreen;
use Sifrious\Molly\Console\Tui\Profile;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\SeamRevision;

require_once __DIR__.'/../Support/SeamFixtures.php';

beforeEach(function () {
    $this->seamWorkspace = seamApplicationFixture();
    $this->seamPlan = app(CreatePlan::class)->handle('Verify readiness through the registered controller.', false);
    // Exploring reads saved records. A model review call would be a defect.
    $this->mock(ReviewChanges::class)->shouldNotReceive('handle');
});

afterEach(fn () => File::deleteDirectory($this->seamWorkspace));

function seamExplore(array $options): array
{
    expect(Artisan::call('molly:seam-explore', [...$options, '--json' => true]))->toBe(0);

    return json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);
}

function seamExploreStep(SeamRevision $revision, string $step, string $key = ''): string
{
    $run = app(RequestSeamStep::class)->handle($revision->id, $revision->digest, $step, $key ?: 'explore-'.$step, 'verifier', false);

    return app(ExecuteSeamStep::class)->handle($run->id)->report['step_result']['state'];
}

function seamExploreStates(array $view): array
{
    return array_column($view['revision']['steps'], 'state', 'id');
}

it('follows a real controller revision through the human lock, completion and a later change without writing anything', function () {
    $revision = app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    $options = ['--workspace' => $this->seamWorkspace, '--revision' => $revision->id];
    foreach (['harness', 'pre'] as $step) {
        expect(seamExploreStep($revision, $step))->toBe('PASS');
    }
    expect(seamExploreStep($revision, 'lock', 'unapproved-lock'))->toBe('REVIEW_REQUIRED');

    $waiting = seamExplore($options);
    expect(seamExploreStates($waiting))->toBe(['harness' => 'passed', 'pre' => 'passed', 'lock' => 'review_required', 'implementation' => 'not_run',
        'post' => 'not_run', 'sensitivity' => 'not_run', 'cleanup' => 'not_run', 'handoff' => 'not_run'])
        ->and($waiting['revision']['steps'][2])->toMatchArray(['error' => 'HUMAN_APPROVAL_REQUIRED', 'needs_person' => 'Passes only after a person locks the protected test with molly:lock-test --approve.'])
        ->and($waiting['revision'])->toMatchArray(['next_step' => 'lock', 'verification_path' => 'baseline_red', 'red' => 'proven_by_pre', 'historical_red' => null, 'completed' => false]);

    app(LockProtectedTest::class)->handle($revision->task_id, true);
    expect(seamExploreStep($revision, 'lock', 'approved-lock'))->toBe('PASS');
    File::ensureDirectoryExists($this->seamWorkspace.'/app/Http/Controllers');
    File::put($this->seamWorkspace.'/app/Http/Controllers/ReadyController.php', "<?php\nnamespace App\\Http\\Controllers;\nclass ReadyController { public function __invoke() { return response()->json(['ready' => true]); } }\n");
    File::put($this->seamWorkspace.'/routes/web.php', "<?php\nIlluminate\\Support\\Facades\\Route::get('/ready', App\\Http\\Controllers\\ReadyController::class);\n");
    foreach (['implementation', 'post', 'sensitivity', 'cleanup'] as $step) {
        expect(seamExploreStep($revision, $step))->toBe('PASS');
    }
    $handoff = app(InspectSeamRun::class)->handle($revision->id)['handoff'];
    app(AcknowledgeSeamHandoff::class)->handle($revision->id, $handoff['revision_digest'], $handoff['candidate_digest'], $handoff['evidence_digest'], 'receiving-verifier');
    expect(seamExploreStep($revision, 'handoff'))->toBe('PASS');

    $saved = SeamRevision::find($revision->id)->getAttributes();
    $runs = Run::count();
    $done = seamExplore($options);
    $text = (Artisan::call('molly:seam-explore', [...$options, '--width' => '80', '--no-interaction' => true]) === 0) ? Artisan::output() : null;
    expect(array_unique(seamExploreStates($done)))->toBe(['harness' => 'passed'])
        ->and($done['revision'])->toMatchArray(['completed' => true, 'next_step' => null, 'completion_blockers' => []])
        ->and($done['revision']['steps'][2]['attempts'])->toBe(2)
        ->and($done['revision']['target'])->toMatchArray(['symbol' => 'App\\Http\\Controllers\\ReadyController', 'resolution' => 'resolved', 'start_line' => 3])
        ->and(collect($done['revision']['files'])->firstWhere('path', 'app/Http/Controllers/ReadyController.php'))->toMatchArray(['before' => null, 'changed' => true])
        ->and(SeamRevision::find($revision->id)->getAttributes())->toBe($saved)->and(Run::count())->toBe($runs)
        // Text and JSON parity: the printed screen is exactly the JSON view drawn without color at the same width.
        ->and($text)->toBe(implode('', array_map(fn (string $line): string => rtrim(' '.$line)."\n", SeamExplorerScreen::render(Profile::pretty(80, color: false), $done))));

    File::put($this->seamWorkspace.'/routes/web.php', File::get($this->seamWorkspace.'/routes/web.php')."// changed after handoff\n");
    $changed = seamExplore($options);
    expect($changed['revision']['freshness'])->toMatchArray(['status' => 'stale', 'reason' => 'STALE_EVIDENCE'])
        ->and(array_unique(seamExploreStates($changed)))->toBe(['harness' => 'stale'])
        ->and(collect($changed['revision']['files'])->firstWhere('path', 'routes/web.php'))->toMatchArray(['after' => null, 'changed' => null]);
});

it('shows a command revision on the already implemented path without claiming historical RED', function () {
    prepareSeamConsoleFixture($this->seamWorkspace);
    $path = $this->seamWorkspace.'/app/Console/ReadyCommand.php';
    File::put($path, str_replace(["'Not ready'", 'return 1;'], ["'Ready'", 'return 0;'], File::get($path)));
    $revision = app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/commands', [...seamConsoleContract(), 'verification_path' => 'already_implemented']);
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    foreach (['harness', 'pre'] as $step) {
        expect(seamExploreStep($revision, $step))->toBe('PASS');
    }

    $view = seamExplore(['--workspace' => $this->seamWorkspace, '--revision' => $revision->id]);
    Artisan::call('molly:seam-explore', ['--workspace' => $this->seamWorkspace, '--revision' => $revision->id, '--section' => 'revision', '--no-interaction' => true]);

    expect($view['revision'])->toMatchArray(['verification_path' => 'already_implemented', 'historical_red' => false, 'next_step' => 'lock'])
        ->and(seamExploreStates($view))->toMatchArray(['harness' => 'passed', 'pre' => 'passed', 'lock' => 'next'])
        ->and($view['revision']['red'])->toBe('not_claimed')
        ->and(preg_replace('/\s+/', ' ', Artisan::output()))->toContain('RED Not claimed: historical_red is false.')->toContain('did not prove RED');
});

it('prints the catalogue overview the same way every time', function () {
    Artisan::call('molly:seam-explore', ['--workspace' => $this->seamWorkspace, '--width' => '80', '--no-interaction' => true]);
    $path = __DIR__.'/../Fixtures/seam-explorer/catalogue-80.txt';
    if (getenv('MOLLY_UPDATE_FIXTURES') === '1') {
        File::put($path, Artisan::output());
    }

    expect(Artisan::output())->toBe(File::get($path))
        ->and(seamExplore(['--workspace' => $this->seamWorkspace])['overview']['capabilities'])->toBe(['executable' => 2, 'pack_unavailable' => 0, 'adapter_unregistered' => 0, 'catalogue_only' => 153]);
});

it('lets a terminal user move between sections with the arrow keys and quit', function () {
    app()->instance(Profile::class, Profile::pretty(80, color: false));
    $sections = ['overview', 'seam', 'quit'];

    $this->artisan('molly:seam-explore', ['--workspace' => $this->seamWorkspace, '--seam' => 'MME-6433'])
        ->expectsChoice('Section', 'seam', $sections)
        ->expectsOutputToContain('Seam MME-6433')
        ->expectsChoice('Section', 'quit', $sections)
        ->assertExitCode(0);
});

it('refuses a section the view does not have and an unknown seam', function () {
    $this->artisan('molly:seam-explore', ['--workspace' => $this->seamWorkspace, '--section' => 'steps', '--no-interaction' => true])->assertExitCode(1);
    expect(Artisan::call('molly:seam-explore', ['--workspace' => $this->seamWorkspace, '--seam' => 'MME-404', '--json' => true]))->toBe(1)
        ->and(json_decode(Artisan::output(), true)['error']['code'])->toBe('INPUT_INVALID');
});
