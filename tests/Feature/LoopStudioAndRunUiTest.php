<?php

use Illuminate\Support\Facades\Http;
use Sifrious\Molly\Http\ProjectGraphController;
use Sifrious\Molly\Loop\CustomStepStore;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;

beforeEach(function (): void {
    $tmp = sys_get_temp_dir().'/molly-loop-steps-'.bin2hex(random_bytes(4));
    mkdir($tmp, 0755, true);
    config()->set('app.key', 'base64:'.base64_encode(random_bytes(32)));
    config()->set('molly.ui.enabled', true);
    config()->set('molly.state_dir', $tmp);
    config()->set('molly.loop.steps_path', $tmp.'/loop-steps.json');
});

it('creates, resolves, toggles, reorders, and deletes scoped custom loop steps in canonical loop-steps.json format', function () {
    $this->get('http://localhost/molly/loop')
        ->assertOk()
        ->assertSee('Customize every');

    $this->post('http://localhost/molly/loop/steps', [
        'name' => 'Subset Blade rule',
        'scope_kind' => 'subset',
        'scope_value' => 'resources/views/*',
        'hook' => 'before_implement',
        'order' => 30,
        'instructions' => 'Open empty-state details tags by default.',
    ])->assertRedirect('http://localhost/molly/loop');

    $this->post('http://localhost/molly/loop/steps', [
        'name' => 'Project Molly rule',
        'scope_kind' => 'project',
        'scope_value' => 'molly',
        'hook' => 'during_implement',
        'order' => 20,
        'instructions' => 'Unset DB_* env vars before running Pest.',
    ])->assertRedirect('http://localhost/molly/loop');

    $this->post('http://localhost/molly/loop/steps', [
        'name' => 'Install global rule',
        'scope_kind' => 'install',
        'hook' => 'before_implement',
        'order' => 10,
        'instructions' => 'Keep commits attributed to Mary Perry.',
    ])->assertRedirect('http://localhost/molly/loop');

    $store = app(CustomStepStore::class);
    expect(basename($store->path()))->toBe('loop-steps.json');

    // Verify bare JSON array & exact Rust CustomStep keys
    $raw = json_decode((string) file_get_contents($store->path()), true);
    expect($raw)->toBeArray()->toHaveCount(3);
    expect(array_keys($raw[0]))->toContain('id', 'name', 'enabled', 'order', 'hook', 'scope_kind', 'scope_value', 'instructions', 'created_at_ms', 'updated_at_ms');

    $steps = $store->all();
    expect($steps)->toHaveCount(3);

    $resolved = $store->resolve($steps, '/workspace/molly', 'MME-9834', ['resources/views/project-graph.blade.php'], false);
    expect(array_column($resolved, 'name'))->toBe([
        'Install global rule',
        'Project Molly rule',
        'Subset Blade rule',
    ]);

    $firstId = $steps[0]['id'];
    $this->post("http://localhost/molly/loop/steps/{$firstId}", [
        'name' => 'Install global rule (edited)',
        'scope_kind' => 'install',
        'scope_value' => '',
        'hook' => 'before_implement',
        'order' => 10,
        'model' => 'qwen3-vl:2b-instruct',
        'instructions' => 'Updated global rule instructions.',
        'enabled' => true,
    ])->assertRedirect('http://localhost/molly/loop');
    expect($store->all()[0]['name'])->toBe('Install global rule (edited)');
    expect($store->all()[0]['instructions'])->toBe('Updated global rule instructions.');

    $this->post("http://localhost/molly/loop/steps/{$firstId}/toggle")->assertRedirect();
    expect($store->all()[0]['enabled'])->toBeFalse();

    $this->post("http://localhost/molly/loop/steps/{$firstId}/move", ['direction' => 'down'])->assertRedirect();
    expect($store->all()[1]['id'])->toBe($firstId);

    $this->post("http://localhost/molly/loop/steps/{$firstId}/delete")->assertRedirect();
    expect($store->all())->toHaveCount(2);
});

it('opens the empty-state details section and exposes graph retrieval filters on /molly/graph (MME-9834)', function () {
    $this->get('http://localhost/molly/graph?q=nonexistent')
        ->assertOk()
        ->assertSee('Graph retrieval &amp; code representation explorer', false)
        ->assertSee('open', false)
        ->assertSee('This snapshot has no relationships yet.');
});

it('renders process pipeline, prompts.jsonl conversation turns, and ask-model controls on the run page', function () {
    $task = Task::query()->create([
        'nickname' => 'Test task',
        'prompt' => 'Check UI',
        'workspace' => base_path(),
        'paths' => ['resources/views/project-graph.blade.php'],
        'test_path' => 'tests/Feature/LoopStudioAndRunUiTest.php',
        'status' => 'completed',
    ]);
    $run = Run::query()->create([
        'task_id' => $task->id,
        'prompt' => 'Check UI',
        'workspace' => base_path(),
        'status' => 'completed',
        'report' => [
            'prompt' => 'Implement graph breakdown',
            'summary' => 'Added SVG breakdown and loop studio.',
            'review' => ['checks' => [['name' => 'pest', 'status' => 'pass']], 'findings' => []],
        ],
    ]);

    $runDir = rtrim((string) config('molly.state_dir'), '/').'/'.$run->id;
    mkdir($runDir, 0755, true);
    file_put_contents($runDir.'/prompts.jsonl', json_encode([
        'attempt' => 1,
        'stage' => 'implement',
        'prompt' => 'Sidecar recorded prompt for attempt 1',
    ])."\n".json_encode([
        'attempt' => 1,
        'stage' => 'implement',
        'response' => 'Sidecar recorded model output for attempt 1',
    ])."\n");

    $this->get("http://localhost/molly/runs/{$run->id}")
        ->assertOk()
        ->assertSee('Process pipeline')
        ->assertSee('Sidecar recorded prompt for attempt 1')
        ->assertSee('Sidecar recorded model output for attempt 1')
        ->assertSee('Ask a model about this run or step');

    $this->post("http://localhost/molly/runs/{$run->id}/ask", [
        'question' => 'Why did this run pass?',
        'step' => 'verify',
        'provider' => 'openai_compatible',
        'model' => 'gpt-4o-mini',
        'endpoint' => '',
        'api_key_env' => 'UNSET_TEST_KEY',
    ])->assertRedirect("http://localhost/molly/runs/{$run->id}");
});

it('asks a loopback OpenAI-compatible endpoint without an API key and sends no Authorization header', function () {
    Http::fake([
        '127.0.0.1:11434/*' => Http::response(['choices' => [['message' => ['content' => 'Loopback model answer for attempt 1.']]]]),
        'localhost:1234/*' => Http::response(['choices' => [['message' => ['content' => 'Localhost model answer.']]]]),
    ]);
    putenv('UNSET_TEST_KEY');
    $task = Task::query()->create([
        'nickname' => 'Loopback ask',
        'prompt' => 'Check loopback ask',
        'workspace' => base_path(),
        'paths' => ['src/Http/RunController.php'],
        'test_path' => 'tests/Feature/LoopStudioAndRunUiTest.php',
        'status' => 'completed',
    ]);
    $run = Run::query()->create([
        'task_id' => $task->id,
        'prompt' => 'Check loopback ask',
        'workspace' => base_path(),
        'status' => 'completed',
        'report' => ['summary' => 'Loopback ask test.'],
    ]);

    foreach (['http://127.0.0.1:11434/v1/chat/completions' => 'Loopback model answer for attempt 1.', 'http://localhost:1234/v1/chat/completions' => 'Localhost model answer.'] as $endpoint => $expected) {
        $this->post("http://localhost/molly/runs/{$run->id}/ask", [
            'question' => 'What changed?',
            'step' => 'model',
            'provider' => 'openai_compatible',
            'model' => 'qwen3-vl:2b-instruct',
            'endpoint' => $endpoint,
            'api_key_env' => 'UNSET_TEST_KEY',
        ])->assertRedirect("http://localhost/molly/runs/{$run->id}")
            ->assertSessionHas('ask_result', fn (array $result): bool => $result['status'] === 'ok' && $result['answer'] === $expected);

        $this->get("http://localhost/molly/runs/{$run->id}")
            ->assertOk()
            ->assertSee($expected)
            ->assertSee('Model answer');
    }

    Http::assertSentCount(2);
    Http::assertSent(fn ($request): bool => ! $request->hasHeader('Authorization'));
});

it('does not call a non-loopback OpenAI-compatible endpoint when the key variable is empty', function () {
    Http::fake();
    putenv('UNSET_TEST_KEY');
    $task = Task::query()->create([
        'nickname' => 'Remote ask',
        'prompt' => 'Check remote ask',
        'workspace' => base_path(),
        'paths' => ['src/Http/RunController.php'],
        'test_path' => 'tests/Feature/LoopStudioAndRunUiTest.php',
        'status' => 'completed',
    ]);
    $run = Run::query()->create([
        'task_id' => $task->id,
        'prompt' => 'Check remote ask',
        'workspace' => base_path(),
        'status' => 'completed',
        'report' => ['summary' => 'Remote ask test.'],
    ]);

    $this->post("http://localhost/molly/runs/{$run->id}/ask", [
        'question' => 'What changed?',
        'step' => 'model',
        'provider' => 'openai_compatible',
        'model' => 'gpt-4o-mini',
        'endpoint' => 'https://api.example.com/v1/chat/completions',
        'api_key_env' => 'UNSET_TEST_KEY',
    ])->assertRedirect("http://localhost/molly/runs/{$run->id}")
        ->assertSessionHas('ask_result', fn (array $result): bool => $result['status'] === 'unconfigured' && str_contains($result['answer'], 'No model was called'));

    Http::assertNothingSent();

    $this->get("http://localhost/molly/runs/{$run->id}")
        ->assertOk()
        ->assertSee('Not sent: the model was not called');
});

it('offers three-graph indexing controls on /molly/graph and reports indexing errors', function () {
    $this->get('http://localhost/molly/graph')
        ->assertOk()
        ->assertSee('Populate Three-Graph Knowledge Store')
        ->assertSee('Index Application Code')
        ->assertSee('Index Framework Docs')
        ->assertSee('Index Work / Runs Graph');

    $missing = sys_get_temp_dir().'/molly-missing-'.bin2hex(random_bytes(4));
    $this->post('http://localhost/molly/graph/index', [
        'kind' => 'framework-docs',
        'workspace' => $missing,
    ])->assertRedirect('http://localhost/molly/graph?workspace='.urlencode($missing))
        ->assertSessionHas('index_result', fn (array $result): bool => $result['ok'] === false && str_contains($result['message'], 'does not exist'));

    $this->followingRedirects()->post('http://localhost/molly/graph/index', [
        'kind' => 'framework-docs',
        'workspace' => $missing,
    ])->assertOk()->assertSee('Not indexed');
});

it('indexes the work graph from /molly/graph into the shared knowledge store when molly-core is built', function () {
    $binary = dirname(__DIR__, 2).'/target/debug/molly-core';
    if (! is_executable($binary)) {
        $this->markTestSkipped('molly-core is not built');
    }
    config()->set('molly.rust_core.binary', $binary);
    $store = sys_get_temp_dir().'/molly-graph-index-'.bin2hex(random_bytes(4)).'/knowledge.sqlite';
    putenv('MOLLY_KNOWLEDGE_STORE='.$store);
    try {
        $state = rtrim((string) config('molly.state_dir'), '/');
        $runDir = $state.'/run-pass-01';
        mkdir($runDir, 0755, true);
        file_put_contents($runDir.'/journal.jsonl', json_encode([
            'type' => 'run_started',
            'run_id' => 'run-pass-01',
            'task' => [
                'id' => 'MME-9834',
                'title' => 'Synthetic work graph fixture',
                'description' => 'Self-contained run fixture for work graph indexing test',
                'authorized_files' => ['src/Http/ProjectGraphController.php'],
            ],
            'ts_ms' => 1700000000000,
        ])."\n");

        $response = $this->post('http://localhost/molly/graph/index', [
            'kind' => 'work',
            'workspace' => base_path(),
            'workspace_id' => 'molly',
        ]);
        $response->assertRedirect();
        $result = session('index_result');
        expect($result['ok'])->toBeTrue(json_encode($result));
        expect($result['message'])->toContain('Work / Runs graph indexed');
        expect(is_file($store))->toBeTrue();
    } finally {
        putenv('MOLLY_KNOWLEDGE_STORE');
    }
});

it('refuses unapproved api_key_env and unapproved remote destinations in RunController::ask', function () {
    Http::fake();
    putenv('AWS_SECRET_ACCESS_KEY=fake-aws-secret-for-test');
    putenv('OPENAI_API_KEY=fake-openai-key-for-test');
    try {
        $task = Task::query()->create([
            'nickname' => 'Security ask',
            'prompt' => 'Check ask security',
            'workspace' => base_path(),
            'paths' => ['src/Http/RunController.php'],
            'test_path' => 'tests/Feature/LoopStudioAndRunUiTest.php',
            'status' => 'completed',
        ]);
        $run = Run::query()->create([
            'task_id' => $task->id,
            'prompt' => 'Check ask security',
            'workspace' => base_path(),
            'status' => 'completed',
            'report' => ['summary' => 'Security ask test.'],
        ]);

        // Unapproved env var rejected
        $this->post("http://localhost/molly/runs/{$run->id}/ask", [
            'question' => 'Leak AWS key?',
            'step' => 'model',
            'provider' => 'openai_compatible',
            'model' => 'gpt-4o-mini',
            'endpoint' => 'https://api.openai.com/v1/chat/completions',
            'api_key_env' => 'AWS_SECRET_ACCESS_KEY',
        ])->assertRedirect("http://localhost/molly/runs/{$run->id}")
            ->assertSessionHas('ask_result', fn (array $r): bool => $r['status'] === 'unconfigured' && str_contains($r['answer'], 'not an allowed configured model provider key'));

        // Unapproved destination rejected even when OPENAI_API_KEY is set
        $this->post("http://localhost/molly/runs/{$run->id}/ask", [
            'question' => 'Exfiltrate key?',
            'step' => 'model',
            'provider' => 'openai_compatible',
            'model' => 'gpt-4o-mini',
            'endpoint' => 'https://evil.example/v1/chat/completions',
            'api_key_env' => 'OPENAI_API_KEY',
        ])->assertRedirect("http://localhost/molly/runs/{$run->id}")
            ->assertSessionHas('ask_result', fn (array $r): bool => $r['status'] === 'unconfigured' && str_contains($r['answer'], 'not a configured destination'));

        Http::assertNothingSent();
    } finally {
        putenv('AWS_SECRET_ACCESS_KEY');
        putenv('OPENAI_API_KEY');
    }
});

it('refuses secret files, symlinks, and oversized files in ProjectGraphController::readNodeSource', function () {
    $ws = sys_get_temp_dir().'/molly-node-src-'.bin2hex(random_bytes(4));
    mkdir($ws.'/src', 0755, true);
    file_put_contents($ws.'/.env', "APP_SECRET=super-secret-value\n");
    file_put_contents($ws.'/src/ok.php', "<?php\n// clean code\n");
    file_put_contents($ws.'/src/big.php', str_repeat('a', 300000));
    file_put_contents($ws.'/src/leaked.php', "OPENAI_API_KEY=sk-1234567890123456789012345\n");
    symlink($ws.'/.env', $ws.'/src/link.php');

    $controller = app(ProjectGraphController::class);

    expect($controller->readNodeSource($ws, ['metadata' => ['file_path' => '.env']]))->toBeNull();
    expect($controller->readNodeSource($ws, ['metadata' => ['file_path' => 'src/link.php']]))->toBeNull();
    expect($controller->readNodeSource($ws, ['metadata' => ['file_path' => 'src/big.php']]))->toBeNull();
    expect($controller->readNodeSource($ws, ['metadata' => ['file_path' => 'src/leaked.php']]))->toBeNull();

    $ok = $controller->readNodeSource($ws, ['metadata' => ['file_path' => 'src/ok.php']]);
    expect($ok)->not->toBeNull();
    expect($ok['source_kind'])->toBe('live_preview');
    expect($ok['lines'])->toContain('clean code');

    // Frozen indexed node with valid content_sha256 succeeds and is labeled frozen_indexed_node
    $frozenText = "<?php\n// frozen indexed\n";
    $frozen = $controller->readNodeSource($ws, [
        'metadata' => [
            'file_path' => 'src/ok.php',
            'content' => $frozenText,
            'content_sha256' => hash('sha256', $frozenText),
        ],
    ]);
    expect($frozen)->not->toBeNull();
    expect($frozen['source_kind'])->toBe('frozen_indexed_node');
    expect($frozen['lines'])->toContain('frozen indexed');

    // Mismatched content_sha256 rejected
    expect($controller->readNodeSource($ws, [
        'metadata' => [
            'file_path' => 'src/ok.php',
            'content' => $frozenText,
            'content_sha256' => 'deadbeef',
        ],
    ]))->toBeNull();
});

it('refuses indexing directories outside the configured workspace in ProjectGraphController::index', function () {
    $outside = sys_get_temp_dir().'/molly-outside-'.bin2hex(random_bytes(4));
    mkdir($outside, 0755, true);

    $this->post('http://localhost/molly/graph/index', [
        'kind' => 'application',
        'workspace' => $outside,
    ])->assertRedirect()
        ->assertSessionHas('index_result', fn (array $r): bool => $r['ok'] === false && str_contains($r['message'], 'outside the configured workspace'));

    $this->post('http://localhost/molly/graph/index', [
        'kind' => 'framework-docs',
        'workspace' => base_path(),
        'docs_dir' => $outside,
    ])->assertRedirect()
        ->assertSessionHas('index_result', fn (array $r): bool => $r['ok'] === false && str_contains($r['message'], 'outside the configured workspace'));
});
