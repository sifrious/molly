<?php

use Illuminate\Contracts\Console\Kernel;
use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Laravel\Ai\Prompts\AgentPrompt;
use Sifrious\Molly\Actions\CheckEnvironment;
use Sifrious\Molly\Actions\CheckModelReadiness;
use Sifrious\Molly\Actions\ConfigureAgent;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\CreateTaskFromStory;
use Sifrious\Molly\Actions\DecideModelFit;
use Sifrious\Molly\Actions\EvaluateWithTypeSafe;
use Sifrious\Molly\Actions\GenerateChanges;
use Sifrious\Molly\Actions\InspectHardware;
use Sifrious\Molly\Actions\InstallModel;
use Sifrious\Molly\Actions\ReadAmpConnections;
use Sifrious\Molly\Actions\ReadWriters;
use Sifrious\Molly\Actions\RecordModelIdentity;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Actions\RunTask;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\LocalOllama;
use Sifrious\Molly\Classification\JevGate;
use Sifrious\Molly\Classification\LaravelAiChoiceClassifier;
use Sifrious\Molly\Classification\LaravelAiClassificationAdapter;
use Sifrious\Molly\Console\MollyChatCommand;
use Sifrious\Molly\Console\MollySetupCommand;
use Sifrious\Molly\Execution\LocalOrbProvider;
use Sifrious\Molly\Hardware\HardwareProbe;
use Sifrious\Molly\Models\Orb;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Settings\AllowedProviders;
use Sifrious\Molly\Usage\ProviderUsage;
use Sifrious\Molly\Usage\RoutingAdvisor;
use Symfony\Component\Process\ExecutableFinder;

/*
 * MOLLY_PROVIDERS limits which providers Molly contacts. Each refusal here is proved by what did
 * not happen: Http::assertNothingSent() and no recorded process that names ollama or amp.
 */

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-allowed-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    File::put($this->workspace.'/artisan', '<?php');
    File::put($this->workspace.'/composer.json', json_encode(['require' => ['laravel/framework' => '^13.0']]));
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    config([
        'ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434'],
        'molly.agent' => 'ollama',
        'molly.model' => 'qwen3:8b',
        'molly.providers' => 'claude',
    ]);
    $this->commands = [];
    Http::preventStrayRequests();
    Http::fake(['127.0.0.1:11434/*' => Http::response(['version' => '0.12.3', 'models' => [['name' => 'qwen3:8b', 'size' => 1]]])]);
    Process::fake(function (PendingProcess $process) {
        $this->commands[] = is_array($process->command) ? implode(' ', $process->command) : $process->command;

        return Process::result('');
    });
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

function expectNoProviderContact(): void
{
    Http::assertNothingSent();
    expect(array_values(preg_grep('/(?<!\.)\b(ollama|amp)\b/', test()->commands)))->toBe([]);
}

/** @return array<string, array<string, string>> the doctor checks by name */
function doctorChecks(string $workspace): array
{
    return array_column(app(CheckEnvironment::class)->handle($workspace)['checks'], null, 'name');
}

dataset('refusing lists', [
    'claude only' => ['claude', 'PROVIDER_NOT_ALLOWED: '],
    'invalid' => ['ollama,mistral', 'PROVIDERS_INVALID: '],
]);

it('sends no model prompt to Ollama', function (string $list, string $code) {
    config(['molly.providers' => $list]);
    ChangeWriter::fake();

    expect(fn () => app(LocalOllama::class)->prompt(ChangeWriter::make(), '{}', runSettings()))->toThrow(RuntimeException::class, $code)
        ->and(fn () => app(GenerateChanges::class)->handle('Return Hello.', ['app/Greeting.php' => '<?php'], 'tests/GreetingTest.php', runSettings()))->toThrow(RuntimeException::class, $code)
        ->and(fn () => app(ReviewChanges::class)->handle('Return Hello.', ['app/Greeting.php' => '<?php'], ['app/Greeting.php' => "<?php\n"], runSettings()))->toThrow(RuntimeException::class, $code)
        ->and(fn () => app(CreateTaskFromStory::class)->handle('Visitors see a greeting.', $this->workspace, ['app/Greeting.php'], 'tests/Feature/HelloTest.php'))->toThrow(RuntimeException::class, $code)
        ->and(Task::count())->toBe(0);

    ChangeWriter::assertNeverPrompted();
    expectNoProviderContact();
})->with('refusing lists');

it('sends no model prompt to Amp', function (string $list, string $code) {
    config(['molly.providers' => $list, 'molly.agent' => 'amp', 'molly.model' => null]);

    expect(fn () => app(GenerateChanges::class)->handle('Return Hello.', ['app/Greeting.php' => '<?php'], 'tests/GreetingTest.php', runSettings()))->toThrow(RuntimeException::class, $code);

    expectNoProviderContact();
})->with(['claude only' => ['claude', 'PROVIDER_NOT_ALLOWED: '], 'ollama only' => ['ollama', 'PROVIDER_NOT_ALLOWED: '], 'invalid' => ['amp,', 'PROVIDERS_INVALID: ']]);

it('measures the machine without asking Ollama anything', function (string $list, string $code) {
    config(['molly.providers' => $list]);
    $probe = app(HardwareProbe::class);

    foreach ([$probe->facts()['ollama'], $probe->ollamaFacts()] as $facts) {
        expect(array_keys($facts))->toBe(['binary_path', 'cli_version', 'api_url', 'api_version', 'installed_models', 'loaded_models']);
        foreach ($facts as $fact) {
            expect($fact['status'])->toBe('unknown')->and($fact['reason'])->toStartWith($code);
        }
    }
    foreach ($probe->memoryFacts()['ollama'] as $fact) {
        expect($fact['status'])->toBe('unknown')->and($fact['reason'])->toStartWith($code);
    }

    expectNoProviderContact();
})->with('refusing lists');

it('keeps the same fact names when Ollama is allowed', function () {
    config(['molly.providers' => null]);
    $names = array_keys(app(HardwareProbe::class)->ollamaFacts());
    config(['molly.providers' => 'claude']);

    expect(array_keys(app(HardwareProbe::class)->ollamaFacts()))->toBe($names);
});

it('reports the list as a failed doctor check instead of checking the provider', function (string $list, string $agent, string $code) {
    config(['molly.providers' => $list, 'molly.agent' => $agent, 'molly.model' => $agent === 'amp' ? null : 'qwen3:8b']);

    $checks = doctorChecks($this->workspace);

    expect($checks['Allowed providers'])->toMatchArray(['status' => 'failed', 'code' => $code])
        ->and($checks['Allowed providers']['message'])->toContain('MOLLY_PROVIDERS')
        ->and($checks)->not->toHaveKeys(['Ollama', 'Amp account', 'Local provider and model']);
    expectNoProviderContact();
})->with([
    'ollama' => ['claude', 'ollama', 'provider_not_allowed'],
    'amp' => ['claude', 'amp', 'provider_not_allowed'],
    'invalid list' => ['claude,,ollama', 'ollama', 'providers_invalid'],
]);

it('exits doctor with a failure that names the list', function () {
    config(['molly.providers' => 'Claude']);

    expect(Artisan::call('molly:doctor', ['--json' => true]))->toBe(1)
        ->and(Artisan::output())->toContain('providers_invalid', 'Claude');
    expectNoProviderContact();
});

it('refuses setup before it runs Amp, asks Ollama, or writes the environment file', function (string $agent) {
    $this->app->useEnvironmentPath($this->workspace);
    app(Kernel::class)->registerCommand(new MollySetupCommand);
    $this->mock(ExecutableFinder::class)->shouldReceive('find')->with('amp')->andReturn('/usr/bin/amp');

    expect(Artisan::call('molly:setup', ['--agent' => $agent, '--json' => true, ...($agent === 'ollama' ? ['--model' => 'qwen3:8b'] : [])]))->toBe(1)
        ->and(Artisan::output())->toContain('PROVIDER_NOT_ALLOWED', $agent)
        ->and(fn () => app(ConfigureAgent::class)->handle($agent, 'qwen3:8b'))->toThrow(RuntimeException::class, 'PROVIDER_NOT_ALLOWED: ')
        ->and(fn () => app(ConfigureAgent::class)->models())->toThrow(RuntimeException::class, 'PROVIDER_NOT_ALLOWED: ')
        ->and(File::exists($this->workspace.'/.env'))->toBeFalse();
    expectNoProviderContact();
})->with(['ollama', 'amp']);

it('opens no Amp session', function () {
    app(Kernel::class)->registerCommand(new MollyChatCommand);
    $this->mock(ExecutableFinder::class)->shouldNotReceive('find');

    expect(Artisan::call('molly:chat', ['--json' => true]))->toBe(1)
        ->and(Artisan::output())->toContain('PROVIDER_NOT_ALLOWED');
    expectNoProviderContact();
});

it('reads no Amp thread', function () {
    $report = app(ReadAmpConnections::class)->handle(['T-00000000-0000-0000-0000-000000000001']);

    expect($report['status'])->toBe('unavailable')->and($report['reason'])->toStartWith('PROVIDER_NOT_ALLOWED: ');
    expectNoProviderContact();
});

it('installs, checks, and suggests no local model', function () {
    expect(fn () => app(InstallModel::class)->plan('gpt-oss:20b'))->toThrow(RuntimeException::class, 'PROVIDER_NOT_ALLOWED: ')
        ->and(fn () => app(InstallModel::class)->install('gpt-oss:20b', authorizedBytes: PHP_INT_MAX))->toThrow(RuntimeException::class, 'PROVIDER_NOT_ALLOWED: ')
        ->and(fn () => app(CheckModelReadiness::class)->handle('gpt-oss:20b', 'sha256:x', '0.12.3', 'x'))->toThrow(RuntimeException::class, 'PROVIDER_NOT_ALLOWED: ');

    $decision = app(DecideModelFit::class)->handle(app(InspectHardware::class)->handle());
    expect($decision)->toMatchArray([
        'status' => 'unknown', 'reasons' => ['provider_not_allowed'], 'install_allowed' => false,
        'install_blockers' => ['provider_not_allowed'], 'model_selection' => null, 'candidates' => [],
    ])->and($decision['message'])->toContain('does not allow ollama');
    expectNoProviderContact();
});

it('records no model identity from Ollama', function () {
    $identity = app(RecordModelIdentity::class)->handle(5, runSettings());

    expect($identity['digest'])->toBe('unavailable')
        ->and($identity['sources']['ollama'])->toStartWith('PROVIDER_NOT_ALLOWED: ');
    expectNoProviderContact();
});

it('refuses a run before it writes a file or a record', function (string $agent) {
    config(['molly.agent' => $agent, 'molly.model' => $agent === 'amp' ? null : 'qwen3:8b']);
    $before = File::allFiles($this->workspace, true);

    expect(fn () => app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings()))
        ->toThrow(RuntimeException::class, 'molly-core run with a Claude workflow')
        ->and(Run::count())->toBe(0)
        ->and(File::allFiles($this->workspace, true))->toEqual($before)
        ->and(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return null;');
    expectNoProviderContact();
})->with(['ollama', 'amp']);

it('leaves a saved task pending and its workspace as it was', function (string $list, string $code) {
    config(['molly.providers' => $list]);
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    $before = File::allFiles($this->workspace, true);

    expect(fn () => app(StartTask::class)->handle($task->id))->toThrow(RuntimeException::class, $code)
        ->and($task->refresh()->status)->toBe('pending')
        ->and($task->attempt_number)->toBe(0)
        ->and(Run::count())->toBe(0)
        ->and(File::allFiles($this->workspace, true))->toEqual($before);
    expectNoProviderContact();
})->with('refusing lists');

it('registers no Orb for a provider the list leaves out, and marks a saved one unhealthy', function (string $runtime) {
    expect(fn () => app(LocalOrbProvider::class)->register('orb', $runtime, $runtime === 'ollama' ? 'qwen3:8b' : null, $this->workspace, $this->workspace))
        ->toThrow(RuntimeException::class, 'PROVIDER_NOT_ALLOWED: ')
        ->and(Orb::count())->toBe(0);

    $orb = Orb::create([
        'name' => 'orb', 'provider' => 'local', 'device' => 'test', 'runtime' => $runtime, 'model' => $runtime === 'ollama' ? 'qwen3:8b' : null,
        'repository_path' => $this->workspace, 'repository_git_dir' => $this->workspace.'/.git', 'worktree_root' => $this->workspace, 'health' => 'healthy',
    ]);
    expect(app(ReadWriters::class)->handle())->each(fn ($row) => $row->ready->toBeFalse());

    app(LocalOrbProvider::class)->check($orb);
    expect($orb->health)->toBe('unhealthy')->and($orb->health_reason)->toStartWith('PROVIDER_NOT_ALLOWED: ');
    expectNoProviderContact();
})->with(['ollama', 'amp']);

it('sends no classification request to TypeSafe', function (string $list, string $code) {
    config(['molly.providers' => $list]);
    $classifier = fakeJev(jevChoice('retry'));
    $gate = app(JevGate::class);

    $answer = app(EvaluateWithTypeSafe::class)->handle(['prompt' => 'Return Hello.', 'verification' => [], 'review' => []]);

    expect($gate->status())->toBe(JevGate::NOT_ALLOWED)
        ->and($gate->available())->toBeFalse()
        ->and($gate->ready())->toBeFalse()
        ->and($answer)->toMatchArray(['status' => 'disabled', 'next_action' => null, 'reason' => $code])
        ->and($classifier->requests)->toBe([])
        ->and(fn () => app(LaravelAiChoiceClassifier::class)->choose([], 'q', 'i', [], 'jev-latest', 1))->toThrow(RuntimeException::class, strtoupper($code))
        ->and(app(LaravelAiClassificationAdapter::class)->available())->toBeFalse()
        ->and(app(LaravelAiClassificationAdapter::class)->classify([])->toArray()['fallback_reason'])->toBe($code)
        ->and(doctorChecks($this->workspace)['Jev'])->toMatchArray(['status' => 'failed', 'code' => $code]);
    expectNoProviderContact();
})->with(['invalid' => ['claude,ampx', 'providers_invalid'], 'claude only' => ['claude', 'provider_not_allowed']]);

it('classifies when the list names typesafe', function () {
    config(['molly.providers' => 'claude,typesafe']);
    $classifier = fakeJev(jevChoice('retry'));

    expect(app(EvaluateWithTypeSafe::class)->handle(['prompt' => 'Return Hello.', 'verification' => [], 'review' => []])['next_action'])->toBe('retry')
        ->and($classifier->requests)->toHaveCount(1);
});

it('suggests only a provider the list allows', function (?string $list, array $order) {
    config(['molly.providers' => $list]);
    $records = array_map(fn (array $provider): array => ['provider' => $provider[0], 'label' => $provider[0], 'cost_class' => $provider[1], 'availability' => ProviderUsage::AVAILABLE], [
        ['ollama', ProviderUsage::COST_LOCAL], ['claude-code', ProviderUsage::COST_SUBSCRIPTION], ['openai-api', ProviderUsage::COST_METERED], ['anthropic-api', ProviderUsage::COST_METERED],
    ]);

    expect((new RoutingAdvisor)->advise($records, true)['recommendation']['order'])->toBe($order)
        ->and((new RoutingAdvisor)->advise($records, false)['recommendation']['order'])->not->toContain('anthropic-api');
})->with([
    'no list' => [null, ['ollama', 'claude-code', 'anthropic-api', 'openai-api']],
    'claude' => ['claude', ['claude-code', 'anthropic-api']],
    'ollama' => ['ollama', ['ollama']],
    'invalid' => ['nope', []],
]);

it('shows a provider the list leaves out as disabled by policy, also from a saved snapshot', function () {
    $home = $this->workspace.'-home';
    putenv('MOLLY_HOME='.$home);
    try {
        config(['molly.providers' => null]);
        Artisan::call('molly:usage', ['--json' => true]);
        config(['molly.providers' => 'claude']);
        $this->commands = [];
        Http::fake();
        foreach ([['--cached' => true], []] as $options) {
            Artisan::call('molly:usage', ['--json' => true, ...$options]);
            $usage = array_column(json_decode(Artisan::output(), true)['providers'], null, 'provider');
            foreach (['ollama', 'openai-api'] as $provider) {
                expect($usage[$provider]['availability'])->toBe('disabled_by_policy')
                    ->and($usage[$provider]['routing']['eligible'])->toBeFalse()
                    ->and($usage[$provider]['routing']['reason'])->toStartWith('PROVIDER_NOT_ALLOWED: ');
            }
            expect($usage['claude-code']['availability'])->not->toBe('disabled_by_policy');
        }
        expect(array_values(preg_grep('/(?<!\.)\bollama\b/', $this->commands)))->toBe([]);
    } finally {
        putenv('MOLLY_HOME');
        File::deleteDirectory($home);
    }
});

it('prompts Ollama when the list names it or there is no list', function (?string $list) {
    config(['molly.providers' => $list]);
    ChangeWriter::fake([['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";']]]]);

    $proposal = app(GenerateChanges::class)->handle('Return Hello.', ['app/Greeting.php' => '<?php'], 'tests/GreetingTest.php', runSettings());

    expect($proposal['summary'])->toBe('Return Hello.');
    ChangeWriter::assertPrompted(fn (AgentPrompt $prompt): bool => $prompt->model === 'qwen3:8b');
    Http::assertSent(fn ($request): bool => $request->url() === 'http://127.0.0.1:11434/api/ps');
})->with(['no list' => [null], 'empty' => [''], 'ollama' => ['ollama'], 'ollama beside claude' => ['claude, ollama'], 'all' => ['all']]);

it('asks doctor to check the provider when the list allows it', function (?string $list) {
    config(['molly.providers' => $list]);

    expect(doctorChecks($this->workspace))->toHaveKey('Ollama')->not->toHaveKey('Allowed providers');

    config(['molly.agent' => 'amp', 'molly.model' => null, 'molly.providers' => $list === null ? null : 'amp']);
    expect(doctorChecks($this->workspace)['Amp account']['status'])->toBe('passed')
        ->and($this->commands)->toContain('amp usage');
})->with(['no list' => [null], 'ollama' => ['ollama']]);

it('asks no model about a run that MOLLY_PROVIDERS leaves out', function (array $input, string $provider) {
    config(['app.key' => 'base64:'.base64_encode(random_bytes(32)), 'molly.ui.enabled' => true, 'molly.providers' => 'claude']);
    Http::fake();
    putenv('OPENAI_API_KEY=not-a-key');
    $run = Run::query()->create([
        'prompt' => 'Check the list',
        'workspace' => base_path(),
        'status' => 'completed',
        'report' => ['summary' => 'Done.'],
    ]);

    $this->post("http://localhost/molly/runs/{$run->id}/ask", ['question' => 'What changed?', 'step' => 'model', ...$input])
        ->assertRedirect("http://localhost/molly/runs/{$run->id}")
        ->assertSessionHas('ask_result', fn (array $result): bool => $result['status'] === 'not_allowed'
            && str_starts_with($result['answer'], 'PROVIDER_NOT_ALLOWED: MOLLY_PROVIDERS does not allow '.$provider));

    Http::assertNothingSent();
    putenv('OPENAI_API_KEY');
})->with([
    'local Ollama' => [['provider' => 'ollama'], 'ollama'],
    'a loopback endpoint' => [['provider' => 'openai_compatible', 'endpoint' => 'http://127.0.0.1:11434/v1/chat/completions'], 'ollama'],
    'a hosted endpoint' => [['provider' => 'openai_compatible', 'endpoint' => 'https://api.openai.com/v1/chat/completions', 'api_key_env' => 'OPENAI_API_KEY'], 'OPENAI_API_KEY'],
]);

it('prints the list for the Ask panel of the Bloom plugin and contacts nobody', function (?string $list, array $payload) {
    config(['molly.providers' => $list]);

    expect(Artisan::call('molly:providers', ['--json' => true]))->toBe($payload['status'] === 'ok' ? 0 : 1)
        ->and(json_decode(Artisan::output(), true))->toBe($payload);
    expectNoProviderContact();
})->with([
    'no list' => [null, ['status' => 'ok', 'limited' => false, 'allowed' => ['claude-code', 'anthropic', 'gemini', 'ollama', 'amp', 'typesafe']]],
    'all' => ['all', ['status' => 'ok', 'limited' => false, 'allowed' => ['claude-code', 'anthropic', 'gemini', 'ollama', 'amp', 'typesafe']]],
    'claude' => ['claude', ['status' => 'ok', 'limited' => true, 'allowed' => ['claude-code', 'anthropic']]],
    'a wrong name' => ['cloud', ['status' => 'error', 'error' => 'PROVIDERS_INVALID: MOLLY_PROVIDERS names "cloud", which is not a provider. Use a comma-separated list of claude-code, anthropic, gemini, ollama, amp, typesafe, claude, or all, or remove MOLLY_PROVIDERS to allow every provider. Then run php artisan config:clear. Molly contacts no provider until the list is valid.']],
]);

it('reads the variable as it is written, so null is a wrong name and not an open list', function (string $value) {
    $_SERVER['MOLLY_PROVIDERS'] = $value;
    try {
        config(['molly.providers' => (require dirname(__DIR__, 2).'/config/molly.php')['providers']]);
    } finally {
        unset($_SERVER['MOLLY_PROVIDERS']);
    }

    expect(fn () => AllowedProviders::fromConfig())->toThrow(RuntimeException::class, 'PROVIDERS_INVALID: MOLLY_PROVIDERS names "'.$value.'"');
})->with(['null', 'empty', '(null)', 'true']);
