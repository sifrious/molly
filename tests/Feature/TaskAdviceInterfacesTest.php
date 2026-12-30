<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Queue;
use Illuminate\Testing\Fluent\AssertableJson;
use Sifrious\Molly\Classification\ChoiceClassification;
use Sifrious\Molly\Mcp\MollyServer;
use Sifrious\Molly\Mcp\MollyTask;
use Sifrious\Molly\Models\Task;

beforeEach(function () {
    $this->freezeTime();
    config(['molly.ui.enabled' => true, 'app.key' => 'base64:'.base64_encode(str_repeat('a', 32)),
        'session.driver' => 'array', 'molly.jev.enabled' => false]);
    Queue::fake();
    $this->task = Task::create(['nickname' => 'health', 'prompt' => 'Test health.', 'workspace' => sys_get_temp_dir(),
        'paths' => ['tests/HealthTest.php'], 'test_path' => 'tests/HealthTest.php', 'status' => 'failed']);
    $this->run = $this->task->runs()->create(['prompt' => $this->task->prompt, 'workspace' => $this->task->workspace,
        'status' => 'failed', 'report' => ['verification' => ['status' => 'failed', 'tests' => 1, 'failures' => 1],
            'review' => ['checks' => [], 'findings' => []]]]);
});

it('shares deterministic fallback advice across CLI MCP and the native web form', function () {
    expect(Artisan::call('molly:advice', ['task' => 'health', '--json' => true]))->toBe(0);
    $expected = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);
    // Each advice call writes its own inference record, so its id and file differ between calls,
    // and the measured durations and the recorded times differ from one call to the next.
    $withoutRecordIdentity = function (mixed $advice): mixed {
        // The MCP tool hands the advice over as an object.
        $advice = json_decode(json_encode($advice, JSON_THROW_ON_ERROR), true, flags: JSON_THROW_ON_ERROR);
        if (is_array($advice)) {
            // Each call stamps its own time, which moves when the calls cross a second.
            unset($advice['recorded_at']);
        }
        if (is_array($advice) && is_array($advice['inference'] ?? null)) {
            unset($advice['inference']['started_at'], $advice['inference']['finished_at']);
            expect($advice['inference']['id'])->toBeString()->and($advice['inference']['evidence_ref'])->toBeString();
            unset($advice['inference']['id'], $advice['inference']['evidence_ref'], $advice['inference']['latency_ms']);
        }
        if (is_array($advice) && is_array($advice['provider'] ?? null)) {
            unset($advice['provider']['duration_ms']);
        }

        return $advice;
    };
    $expected = $withoutRecordIdentity($expected);

    $this->post('/molly/tasks/health/advice')->assertOk()->assertViewHas('advice', fn (mixed $advice): bool => $withoutRecordIdentity($advice) === $expected)
        ->assertSee('Jev classification is disabled')->assertSee('Retry permitted')->assertSee('Molly used saved task state and checks only.')
        ->assertSee('Jev is disabled, so this is deterministic guidance.');
    MollyServer::tool(MollyTask::class, ['operation' => 'advice', 'id' => 'health'])->assertOk()
        ->assertStructuredContent(fn (AssertableJson $json) => $json->where('advice', fn (mixed $advice): bool => $withoutRecordIdentity($advice) === $expected));
    expect($withoutRecordIdentity($this->run->fresh()->report['advice']))->toBe($expected)
        ->and($this->run->fresh()->report['verification']['failures'])->toBe(1)
        ->and($this->run->fresh()->status)->toBe('failed')->and($this->task->fresh()->status)->toBe('failed');
    Queue::assertNothingPushed();
    Http::assertNothingSent();
    $this->get('/molly/runs/'.$this->run->id)->assertOk()->assertSee('Saved next-step advice')->assertSee('Jev is disabled');
    $this->artisan('molly:show', ['run' => $this->run->id])->expectsOutputToContain('Saved next-step advice')->assertSuccessful();
});

it('does not call Jev when reading the task page and exposes a protected native advice form', function () {
    $jev = fakeJev(jevChoice('retry'));

    $this->get('/molly/tasks/health')->assertOk()->assertSee('Get next-step advice')
        ->assertSee('action="'.route('molly.tasks.advice', $this->task->id).'"', false)->assertSee('name="_token"', false);
    expect($this->run->fresh()->report)->not->toHaveKey('advice')->and($jev->requests)->toBe([]);
    Http::assertNothingSent();
});

it('escapes model metadata and presents a retry as advice without executing it', function () {
    $jev = fakeJev(new ChoiceClassification('retry', ['continue' => 0.01, 'retry' => 0.95, 'stop' => 0.02, 'needs_review' => 0.02], 0.95, '<script>bad()</script>'));

    $this->post('/molly/tasks/health/advice')->assertOk()->assertSee('Jev recommends another bounded attempt.')
        ->assertSee('php artisan molly:retry health')->assertSee('<script>bad()</script>')->assertDontSee('<script>bad()</script>', false);
    expect($jev->requests)->toHaveCount(1);
    Http::assertNothingSent();
    Queue::assertNothingPushed();
    $this->assertDatabaseCount('molly_runs', 1);
    expect($this->task->fresh()->status)->toBe('failed');
});

it('rejects unknown tasks and invalid MCP advice requests', function () {
    $this->post('/molly/tasks/missing/advice')->assertNotFound();
    MollyServer::tool(MollyTask::class, ['operation' => 'advice'])->assertHasErrors(['id']);
    MollyServer::tool(MollyTask::class, ['operation' => 'advice', 'id' => 'missing'])->assertHasErrors()->assertSee('TASK_NOT_FOUND');
    Http::assertNothingSent();
});

it('explains when changed evidence prevents applying a returned recommendation', function () {
    $jev = fakeJev(function (): ChoiceClassification {
        $this->run->update(['report' => ['verification' => ['status' => 'failed', 'tests' => 2, 'failures' => 2]]]);

        return jevChoice('retry', confidence: 0.95);
    });

    $this->post('/molly/tasks/health/advice')->assertOk()
        ->assertSee('Saved evidence changed during the request')
        ->assertSee('Molly used saved task state and checks.')
        ->assertDontSee('returned a choice from the allowed options.');
    expect($jev->requests)->toHaveCount(1);
    Http::assertNothingSent();
    Queue::assertNothingPushed();
    expect($this->run->fresh()->report['advice']['next_action'])->toBe('inspect');
});

it('rejects remote advice requests before contacting the provider', function () {
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.10'])->post('/molly/tasks/health/advice')->assertForbidden();
    Http::assertNothingSent();
    expect($this->run->fresh()->report)->not->toHaveKey('advice');
});

it('requires a CSRF token to request advice outside the test bypass', function () {
    $this->app->detectEnvironment(fn () => 'local');
    try {
        $this->post('/molly/tasks/health/advice')->assertStatus(419);
        Http::assertNothingSent();
        expect($this->run->fresh()->report)->not->toHaveKey('advice');
    } finally {
        $this->app->detectEnvironment(fn () => 'testing');
    }
});

it('renders the same normalized provider details in the local page and terminal', function (string $scenario, string $status, string $reason): void {
    $rawFailure = 'private-provider-diagnostic-for-fixture';
    match ($scenario) {
        'evaluated' => fakeJev(jevChoice('retry', confidence: 0.95)),
        'low confidence' => fakeJev(jevChoice('retry', confidence: 0.30)),
        'unavailable' => fakeJev(new RuntimeException($rawFailure)),
        'disabled' => null,
    };
    expect(Artisan::call('molly:advice', ['task' => 'health']))->toBe(0);
    $cli = Artisan::output();
    $keys = array_flip(['name', 'status', 'reason']);
    $expected = ['name' => 'typesafe', 'status' => $status, 'reason' => $reason];
    expect(array_intersect_key($this->run->fresh()->report['advice']['provider'], $keys))->toBe($expected);
    $web = $this->post('/molly/tasks/health/advice')->assertOk();
    expect(array_intersect_key($this->run->fresh()->report['advice']['provider'], $keys))->toBe($expected)
        ->and($this->task->fresh()->status)->toBe('failed')
        ->and($this->run->fresh()->status)->toBe('failed');
    Queue::assertNothingPushed();
    Http::assertNothingSent();

    $readableStatus = ucfirst(str_replace('_', ' ', $status));
    $readableReason = ucfirst(str_replace('_', ' ', $reason));
    $web->assertSee('Provider status')->assertSee($readableStatus)
        ->assertSee('Provider reason')->assertSee($readableReason)->assertDontSee($rawFailure);
    expect($cli)->not->toContain($rawFailure)
        ->toMatch('/\bProvider\h+[│|]?\h*typesafe\b/u')
        ->toMatch('/Provider status[^\n]*'.preg_quote($readableStatus, '/').'/')
        ->toMatch('/Provider reason[^\n]*'.preg_quote($readableReason, '/').'/');
})->with([
    'evaluated' => ['evaluated', 'evaluated', 'evaluated'],
    'disabled' => ['disabled', 'disabled', 'jev_disabled'],
    'unavailable' => ['unavailable', 'needs_review', 'provider_error'],
    'low confidence' => ['low confidence', 'needs_review', 'low_confidence'],
]);
