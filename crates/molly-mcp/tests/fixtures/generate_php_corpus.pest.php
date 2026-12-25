<?php

// Regenerates the fixtures that tests/read_tools.rs compares molly-mcp with:
//   tests/fixtures/knowledge.sqlite       the PHP-built tarpit and NativePHP graphs
//   tests/fixtures/php-read-corpus.json   PHP's structured replies for molly_knowledge and molly_plan show
//
// Pest runs files under tests/Feature. Copy this file there, run it, and delete the copy:
//   cp crates/molly-mcp/tests/fixtures/generate_php_corpus.pest.php tests/Feature/R8CorpusTest.php
//   vendor/bin/pest tests/Feature/R8CorpusTest.php
//   rm tests/Feature/R8CorpusTest.php

use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Illuminate\Validation\ValidationException;
use Laravel\Mcp\Request;
use Laravel\Mcp\ResponseFactory;
use Sifrious\Molly\Actions\AnswerPlan;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\IndexNativePhpKnowledge;
use Sifrious\Molly\Actions\IndexTarpitKnowledge;
use Sifrious\Molly\Mcp\MollyKnowledge;
use Sifrious\Molly\Mcp\MollyPlan;
use Sifrious\Molly\Mcp\MollyVerify;

function r8Structured(object $tool, array $arguments): array
{
    try {
        $response = app()->call([$tool, 'handle'], ['request' => new Request($arguments)]);
    } catch (ValidationException $exception) {
        return ['ok' => false, 'validation' => array_map(fn ($rules) => array_keys($rules), $exception->validator->failed())];
    }
    if ($response instanceof ResponseFactory) {
        return ['ok' => true, 'structured' => $response->getStructuredContent()];
    }

    return ['ok' => false, 'error' => (string) $response->content()];
}

it('writes the molly-mcp read corpus', function () {
    $directory = dirname(__DIR__, 2).'/crates/molly-mcp/tests/fixtures';
    $database = $directory.'/knowledge.sqlite';
    @unlink($database);
    @unlink($database.'-wal');
    @unlink($database.'-shm');
    config()->set('molly.knowledge.database', $database);
    app(IndexTarpitKnowledge::class)->handle();
    app(IndexNativePhpKnowledge::class)->handle();

    $knowledge = [];
    $queries = [
        ['concept' => 'Tarpit', 'namespace' => 'tarpit', 'depth' => 1, 'limit' => 20],
        ['concept' => 'tarpit', 'namespace' => 'tarpit'],
        ['concept' => 'Cleverness', 'namespace' => 'tarpit', 'depth' => 3, 'limit' => 40],
        ['concept' => 'Cleverness', 'namespace' => 'tarpit', 'depth' => 0, 'limit' => 1],
        ['concept' => 'loan', 'namespace' => 'tarpit', 'limit' => 2],
        ['concept' => 'zzzz-no-such-concept', 'namespace' => 'tarpit'],
        ['concept' => 'Mobile', 'namespace' => 'nativephp', 'version' => 'mobile-4', 'depth' => 1, 'limit' => 20],
        ['concept' => 'Desktop', 'namespace' => 'nativephp', 'version' => 'desktop-2'],
        ['concept' => 'window', 'namespace' => 'nativephp', 'version' => 'desktop-2', 'depth' => 3, 'limit' => 40],
        ['concept' => 'Mobile', 'namespace' => 'nativephp', 'version' => 'mobile-4', 'relations' => ['contains', 'uses']],
        ['concept' => 'Mobile', 'namespace' => 'nativephp'],
        ['concept' => 'Mobile', 'namespace' => 'nativephp', 'version' => 'desktop-3'],
        ['concept' => 'Tarpit', 'namespace' => 'tarpit', 'version' => 'notes-1999-01-01'],
        ['concept' => '%', 'namespace' => 'tarpit'],
        ['concept' => '50%_off', 'namespace' => 'tarpit'],
        ['concept' => 'Tarpit', 'namespace' => '', 'version' => 'notes-2026-09-17'],
        ['concept' => 'Mobile', 'namespace' => 'nativephp', 'version' => ''],
    ];
    foreach ($queries as $arguments) {
        $knowledge[] = ['arguments' => $arguments] + r8Structured(new MollyKnowledge, $arguments);
    }

    Carbon::setTestNow(Carbon::parse('2026-12-01 09:30:15', 'UTC'));
    DB::table('molly_plans')->delete();
    $plans = [];
    $guided = app(CreatePlan::class)->handle('Create a mobile queue dashboard with unicode: café ☕.');
    $plans['fresh'] = $guided->id;
    $partial = app(CreatePlan::class)->handle('Plan a report about queue Retry and Eloquent models.');
    app(AnswerPlan::class)->handle($partial->id, 'outcome', 'Ship a dashboard.');
    app(AnswerPlan::class)->handle($partial->id, 'state', 'Laravel 13, NativePHP mobile.');
    $plans['partial'] = $partial->id;
    $full = app(CreatePlan::class)->handle('Validation and routing plan.');
    foreach (['outcome', 'state', 'laravel', 'boundaries', 'verification'] as $step) {
        app(AnswerPlan::class)->handle($full->id, $step, 'Decision for '.$step.' with queue and validation.');
    }
    $plans['full'] = $full->id;
    $skipped = app(CreatePlan::class)->handle('Skip the guided review.', false);
    $plans['skip'] = $skipped->id;
    $suggested = app(CreatePlan::class)->handle('A plan with a stored suggestion.');
    DB::table('molly_plans')->where('id', $suggested->id)->update(['suggestion' => json_encode(['status' => 'fallback', 'advice' => ['Name the outcome.'], 'note' => "caf\u{e9}"])]);
    $plans['suggested'] = $suggested->id;

    $show = [];
    foreach ($plans as $name => $id) {
        $show[] = ['name' => $name, 'arguments' => ['operation' => 'show', 'id' => $id]] + r8Structured(new MollyPlan, ['operation' => 'show', 'id' => $id]);
    }
    $show[] = ['name' => 'missing', 'arguments' => ['operation' => 'show', 'id' => 'no-such-plan']] + r8Structured(new MollyPlan, ['operation' => 'show', 'id' => 'no-such-plan']);

    // Saved verification evidence, as PHP's EvidenceRecorder writes it.
    $evidence = sys_get_temp_dir().'/molly-r8-evidence-'.bin2hex(random_bytes(4));
    $empty = $evidence.'-empty';
    mkdir($empty, 0700, true);
    $files = [
        'latest.json' => ['schema' => 'molly.acceptance-verification-pointer/1', 'run_id' => 'run-1', 'candidate_sha' => null, 'updated_at' => null],
        'runs/run-1/result.json' => ['schema' => 'molly.acceptance-verification/1', 'status' => 'completed', 'exit_code' => 0, 'run_id' => 'run-1', 'checks' => [], 'summary' => ['passes' => 1]],
        'runs/run-1/checks/M04.2/attempt-1.json' => ['check_id' => 'M04.2', 'attempt' => 1, 'status' => 'blocked'],
        'runs/run-1/checks/M04.2/attempt-2.json' => ['check_id' => 'M04.2', 'attempt' => 2, 'status' => 'passed'],
    ];
    foreach ($files as $path => $document) {
        @mkdir(dirname($evidence.'/'.$path), 0700, true);
        file_put_contents($evidence.'/'.$path, json_encode($document, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES).PHP_EOL);
    }
    $verify = [];
    $calls = [
        ['which' => 'full', 'arguments' => ['operation' => 'latest']],
        ['which' => 'empty', 'arguments' => ['operation' => 'latest']],
        ['which' => 'full', 'arguments' => ['operation' => 'check_evidence', 'check_id' => 'M04.2']],
        ['which' => 'full', 'arguments' => ['operation' => 'check_evidence', 'check_id' => 'M04.2', 'attempt' => 1]],
        ['which' => 'full', 'arguments' => ['operation' => 'check_evidence', 'check_id' => 'M04.2', 'attempt' => 3]],
        ['which' => 'full', 'arguments' => ['operation' => 'check_evidence', 'check_id' => 'M04.9']],
        ['which' => 'empty', 'arguments' => ['operation' => 'check_evidence', 'check_id' => 'M04.2']],
    ];
    foreach ($calls as $call) {
        $arguments = $call['arguments'] + ['evidence' => $call['which'] === 'full' ? $evidence : $empty];
        $verify[] = $call + r8Structured(app(MollyVerify::class), $arguments);
    }

    $rows = DB::table('molly_plans')->orderBy('id')->get()->map(fn ($row) => (array) $row)->all();
    file_put_contents($directory.'/php-read-corpus.json', json_encode(['knowledge' => $knowledge, 'plan_rows' => $rows, 'plan_show' => $show, 'verify_files' => $files, 'verify' => $verify], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
    expect(true)->toBeTrue();
});
