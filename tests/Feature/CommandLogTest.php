<?php

use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\ReportCommandsToHub;
use Sifrious\Molly\CommandLog\CommandLog;
use Sifrious\Molly\CommandLog\CommandRecord;
use Sifrious\Molly\CommandLog\SealedEnvelope;
use Sifrious\Molly\Contracts\LifecycleEventType;

function commandLogBase64url(string $raw): string
{
    return rtrim(strtr(base64_encode($raw), '+/', '-_'), '=');
}

/** @return array{public: string, private: string} */
function commandLogKeys(): array
{
    $pair = sodium_crypto_box_keypair();

    return [
        'public' => SealedEnvelope::PUBLIC_KEY_PREFIX.commandLogBase64url(sodium_crypto_box_publickey($pair)),
        'private' => SealedEnvelope::PRIVATE_KEY_PREFIX.commandLogBase64url(sodium_crypto_box_secretkey($pair)),
    ];
}

function commandLogHubConfig(string $directory, array $values): void
{
    File::ensureDirectoryExists($directory);
    $lines = array_map(fn (string $key, string $value): string => "{$key} = {$value}", array_keys($values), $values);
    file_put_contents($directory.'/config', implode("\n", $lines)."\n");
    config()->set('molly.command_log.hub.config_file', $directory.'/config');
}

/** @return list<array<string, mixed>> */
function commandLogLines(string $workspace): array
{
    $lines = [];
    foreach (glob($workspace.'/.molly/commands/*.jsonl') ?: [] as $file) {
        foreach (file($file, FILE_IGNORE_NEW_LINES) as $line) {
            $lines[] = json_decode($line, true);
        }
    }

    return $lines;
}

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-command-log-'.Str::random(8);
    $this->hubDirectory = sys_get_temp_dir().'/molly-command-log-hub-'.Str::random(8);
    File::ensureDirectoryExists($this->workspace);
    $this->taskId = (string) Str::uuid();
    $this->runId = (string) Str::uuid();
    config()->set('molly.agent', 'ollama');
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
    File::deleteDirectory($this->hubDirectory);
});

it('appends one chained record per lifecycle event and drops the payload without a key', function (): void {
    commandLogHubConfig($this->hubDirectory, ['machine_name' => 'Test Mac']);
    $record = app(RecordLifecycleEvent::class);

    $record->handle($this->workspace, LifecycleEventType::Created, $this->taskId, null, ['prompt' => 'private prompt text', 'ticket' => 'mme-42']);
    $record->handle($this->workspace, LifecycleEventType::AgentStarted, $this->taskId, $this->runId);

    $lines = commandLogLines($this->workspace);
    expect($lines)->toHaveCount(2)
        ->and($lines[0])->toMatchArray([
            'schema' => 'molly.command.v1', 'sequence' => 1, 'command' => 'created', 'machine' => 'Test Mac',
            'agent' => 'ollama', 'session' => null, 'item' => $this->taskId, 'ticket' => 'MME-42', 'result' => 'ok',
            'sealed' => null, 'previous_hash' => null,
        ])
        ->and($lines[1])->toMatchArray(['sequence' => 2, 'command' => 'agent_started', 'session' => $this->runId, 'previous_hash' => $lines[0]['hash']])
        ->and(implode("\n", array_map('json_encode', $lines)))->not->toContain('private prompt text')
        ->and(app(CommandLog::class)->verify($this->workspace))->toMatchArray(['intact' => true, 'checked' => 2]);
});

it('seals the payload to the health public key so only the private key opens it', function (): void {
    $keys = commandLogKeys();
    commandLogHubConfig($this->hubDirectory, ['health_public_key' => $keys['public']]);

    app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::ProposalReceived, $this->taskId, $this->runId, ['reply' => 'private reply text']);

    $line = commandLogLines($this->workspace)[0];
    expect(json_encode($line))->not->toContain('private reply text')
        ->and($line['sealed'])->toMatchArray(['v' => 1, 'alg' => 'x25519-hkdf-sha256-aes256gcm', 'kid' => SealedEnvelope::publicKeyId($keys['public'])])
        ->and(SealedEnvelope::open($line['sealed'], $keys['private']))->toMatchArray([
            'command' => 'proposal_received',
            'payload' => ['reply' => 'private reply text'],
        ]);

    expect(fn () => SealedEnvelope::open($line['sealed'], commandLogKeys()['private']))->toThrow(RuntimeException::class, 'UNSEAL_FAILED');
});

it('marks failed steps as failed', function (): void {
    $record = app(RecordLifecycleEvent::class);
    $record->handle($this->workspace, LifecycleEventType::CommandFailed, $this->taskId, $this->runId);
    $record->handle($this->workspace, LifecycleEventType::VerificationFinished, $this->taskId, $this->runId, ['passed' => false]);
    $record->handle($this->workspace, LifecycleEventType::CheckRecorded, $this->taskId, $this->runId, ['state' => 'FAIL']);
    $record->handle($this->workspace, LifecycleEventType::CommandCompleted, $this->taskId, $this->runId, ['state' => 'PASS']);

    expect(array_column(commandLogLines($this->workspace), 'result'))->toBe(['failed', 'failed', 'failed', 'ok']);
});

it('logs only the configured event types', function (): void {
    config()->set('molly.command_log.events', ['approval_requested']);
    $record = app(RecordLifecycleEvent::class);
    $record->handle($this->workspace, LifecycleEventType::Created, $this->taskId);
    $record->handle($this->workspace, LifecycleEventType::ApprovalRequested, $this->taskId, $this->runId);

    expect(array_column(commandLogLines($this->workspace), 'command'))->toBe(['approval_requested']);
});

it('logs nothing when the command log is off', function (): void {
    config()->set('molly.command_log.enabled', false);
    app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::Created, $this->taskId);

    expect(commandLogLines($this->workspace))->toBe([]);
});

it('finds an edited, removed or reordered record', function (): void {
    $record = app(RecordLifecycleEvent::class);
    foreach ([LifecycleEventType::Created, LifecycleEventType::AgentStarted, LifecycleEventType::Stopped] as $type) {
        $record->handle($this->workspace, $type, $this->taskId, $this->runId);
    }
    $file = glob($this->workspace.'/.molly/commands/*.jsonl')[0];
    $lines = file($file, FILE_IGNORE_NEW_LINES);
    $edited = json_decode($lines[1], true);
    $edited['result'] = 'failed';
    file_put_contents($file, implode("\n", [$lines[0], json_encode($edited), $lines[2]])."\n");

    expect(app(CommandLog::class)->verify($this->workspace))->toMatchArray(['intact' => false])
        ->and(app(CommandLog::class)->verify($this->workspace)['problems'])->toBe(['Record 2 does not match its hash.']);

    file_put_contents($file, $lines[0]."\n".$lines[2]."\n");
    expect(app(CommandLog::class)->verify($this->workspace)['problems'])->toBe([
        'Record 3 follows record 1; records are missing between them.',
        'Record 3 does not link to record 1.',
    ]);
});

it('deletes day files older than the retention setting and keeps the chain readable', function (): void {
    $log = app(CommandLog::class);
    $directory = $log->directory($this->workspace);
    app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::Created, $this->taskId);
    $today = basename(glob($directory.'/*.jsonl')[0]);
    copy($directory.'/'.$today, $directory.'/2000-01-01.jsonl');

    config()->set('molly.command_log.retention_days', null);
    expect($log->prune($this->workspace))->toBe([]);

    config()->set('molly.command_log.retention_days', 30);
    expect($log->prune($this->workspace))->toBe(['2000-01-01.jsonl'])
        ->and(basename(glob($directory.'/*.jsonl')[0]))->toBe($today);
});

it('continues the sequence across days and prunes when a new day starts', function (): void {
    $log = app(CommandLog::class);
    $directory = $log->directory($this->workspace);
    app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::Created, $this->taskId);
    $line = json_decode(file(glob($directory.'/*.jsonl')[0], FILE_IGNORE_NEW_LINES)[0], true);
    File::delete(glob($directory.'/*.jsonl'));
    $old = [...$line, 'sent_at' => '2000-01-01T00:00:00+00:00'];
    $old['hash'] = CommandRecord::fromArray($old)->computeHash();
    file_put_contents($directory.'/2000-01-01.jsonl', json_encode($old)."\n");

    app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::AgentStarted, $this->taskId, $this->runId);

    $lines = commandLogLines($this->workspace);
    expect(glob($directory.'/2000-01-01.jsonl'))->toBe([])
        ->and($lines)->toHaveCount(1)
        ->and($lines[0])->toMatchArray(['sequence' => 2, 'previous_hash' => $old['hash']])
        ->and($log->verify($this->workspace))->toMatchArray(['intact' => true, 'starts_after_pruned' => true]);
});

it('sends a sealed summary to the hub health endpoint at most once per interval', function (): void {
    $keys = commandLogKeys();
    commandLogHubConfig($this->hubDirectory, ['url' => 'https://hub.test/', 'token' => 'nyu_test_token', 'health_public_key' => $keys['public']]);
    Http::fake(['https://hub.test/api/v1/health' => Http::response(['status' => 'recorded', 'data' => []])]);

    $record = app(RecordLifecycleEvent::class);
    $record->handle($this->workspace, LifecycleEventType::Created, $this->taskId, null, ['ticket' => 'MME-7']);
    $record->handle($this->workspace, LifecycleEventType::Failed, $this->taskId, $this->runId, ['error' => 'private error text']);

    Http::assertSentCount(1);
    Http::assertSent(function (Request $request) use ($keys): bool {
        $body = $request->data();
        $details = SealedEnvelope::open($body['sealed'], $keys['private']);

        return $request->hasHeader('Authorization', 'Bearer nyu_test_token')
            && $request->method() === 'POST'
            && $body['agent'] === 'molly' && $body['reporter'] === 'molly' && $body['kind'] === 'service'
            && $body['status'] === 'ok' && $body['interval_seconds'] === 300
            && ! array_key_exists('summary', $body) && ! array_key_exists('metrics', $body)
            && $details['agent'] === 'molly' && $details['sent_at'] === $body['sent_at']
            && $details['metrics']['commands_total'] === 1
            && $details['commands'][0]['ticket'] === 'MME-7'
            && ! str_contains(json_encode($body), 'MME-7');
    });

    $result = app(ReportCommandsToHub::class)->handle($this->workspace);
    expect($result)->toMatchArray(['status' => 'sent', 'reported' => 'warn', 'key' => SealedEnvelope::publicKeyId($keys['public'])]);
    Http::assertSentCount(2);
});

it('sends nothing on a dry run, without a key, or when the hub is not set up', function (): void {
    $keys = commandLogKeys();
    Http::fake();

    commandLogHubConfig($this->hubDirectory, ['url' => 'https://hub.test', 'token' => 'nyu_test_token']);
    app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::Created, $this->taskId);
    expect(fn () => app(ReportCommandsToHub::class)->handle($this->workspace))->toThrow(RuntimeException::class, 'HUB_KEY_MISSING');

    commandLogHubConfig($this->hubDirectory, ['health_public_key' => $keys['public']]);
    $dryRun = app(ReportCommandsToHub::class)->handle($this->workspace, dryRun: true);
    expect($dryRun['status'])->toBe('dry_run')
        ->and($dryRun['sealed_details']['metrics']['commands_total'])->toBe(1);
    expect(fn () => app(ReportCommandsToHub::class)->handle($this->workspace))->toThrow(RuntimeException::class, 'HUB_NOT_CONFIGURED');

    Http::assertNothingSent();
});

it('does not stop a run when the hub refuses the report', function (): void {
    commandLogHubConfig($this->hubDirectory, ['url' => 'https://hub.test', 'token' => 'nyu_test_token', 'health_public_key' => commandLogKeys()['public']]);
    Http::fake(['*' => Http::response(['message' => 'down'], 530)]);

    expect(app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::Created, $this->taskId))->toBeTrue()
        ->and(commandLogLines($this->workspace))->toHaveCount(1);
    Http::assertSentCount(1);
});

it('replays the log with molly:commands, filtered, unsealed and verified', function (): void {
    $keys = commandLogKeys();
    commandLogHubConfig($this->hubDirectory, ['health_public_key' => $keys['public']]);
    file_put_contents($this->hubDirectory.'/health-private-key', $keys['private']."\n");
    $record = app(RecordLifecycleEvent::class);
    $record->handle($this->workspace, LifecycleEventType::Created, $this->taskId, null, ['ticket' => 'MME-1', 'prompt' => 'first']);
    $record->handle($this->workspace, LifecycleEventType::Created, (string) Str::uuid(), null, ['ticket' => 'MME-2']);

    $this->artisan('molly:commands', ['--workspace' => $this->workspace, '--ticket' => 'MME-1', '--unseal' => true, '--json' => true])
        ->expectsOutputToContain('"prompt":"first"')
        ->doesntExpectOutputToContain('MME-2')
        ->assertSuccessful();

    $this->artisan('molly:commands', ['--workspace' => $this->workspace, '--verify' => true, '--json' => true])
        ->expectsOutputToContain('"intact":true')
        ->assertSuccessful();
});

it('refuses to unseal without the private key', function (): void {
    commandLogHubConfig($this->hubDirectory, ['health_public_key' => commandLogKeys()['public']]);
    app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::Created, $this->taskId);

    $this->artisan('molly:commands', ['--workspace' => $this->workspace, '--unseal' => true, '--json' => true])
        ->expectsOutputToContain('UNSEAL_KEY_MISSING')
        ->assertFailed();
});
