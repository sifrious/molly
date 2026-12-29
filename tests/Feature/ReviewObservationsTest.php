<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Laravel\Ai\Prompts\AgentPrompt;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Actions\RunTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Complexity\Structure\ReviewObservations;
use Sifrious\Molly\Complexity\Structure\StructureEvidence;
use Sifrious\Molly\Contracts\JsonDocument;
use Sifrious\Molly\Models\Run;

function observedLongFunction(int $bodyLines = 45): string
{
    $body = '';
    for ($line = 1; $line <= $bodyLines; $line++) {
        $body .= "    \$parts[] = 'part {$line}';\n";
    }

    return "<?php\n\nfunction greeting(): string\n{\n{$body}    return implode('', \$parts);\n}\n";
}

function observedReview(array $findings = []): array
{
    $checks = array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding in the supplied files.']);
    foreach ($findings as $finding) {
        $checks[$finding['code']] = ['status' => 'findings', 'evidence' => 'See the finding.'];
    }

    return ['checks' => $checks, 'findings' => $findings];
}

function observedFinding(array $observations, string $severity = 'warning', string $path = 'app/Greeting.php'): array
{
    return [
        'code' => 'F', 'classification' => 'accidental', 'severity' => $severity, 'path' => $path, 'line' => 3,
        'problem' => 'The function lists each part by hand.', 'recommendation' => 'Build the parts in a loop.',
        'observations' => $observations,
    ];
}

function observedPacket(array $before, array $after): array
{
    return ReviewObservations::from(app(StructureEvidence::class)->compare($before, $after), $before, $after);
}

function runObserved(array $proposal, array|Closure $review, array $verification = ['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]): Run
{
    ChangeWriter::fake([$proposal])->preventStrayPrompts();
    TarpitReviewer::fake([$review])->preventStrayPrompts();
    test()->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn($verification);

    return app(RunTask::class)->handle('Return a greeting.', test()->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());
}

/** The observations the reviewer received, read back from the prompt. */
function promptedStructure(string $prompt): array
{
    return json_decode($prompt, true, flags: JSON_THROW_ON_ERROR)['structure'];
}

describe('the review', function () {
    beforeEach(function () {
        Http::preventStrayRequests();
        config(['ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434'], 'molly.model' => 'local-test-model']);
        $this->before = ['app/Greeting.php' => "<?php\n\nfunction greeting(): string\n{\n    return 'Hi';\n}\n"];
        $this->after = ['app/Greeting.php' => observedLongFunction()];
        $this->packet = observedPacket($this->before, $this->after);
    });

    it('gives the reviewer the measured observations with the task and files', function () {
        TarpitReviewer::fake([observedReview()])->preventStrayPrompts();

        $review = app(ReviewChanges::class)->handle('Return a greeting.', $this->before, $this->after, runSettings(), structure: $this->packet);

        TarpitReviewer::assertPrompted(fn (AgentPrompt $prompt): bool => array_keys(json_decode($prompt->prompt, true)) === ['task', 'structure', 'before', 'after']
            && promptedStructure($prompt->prompt) === $this->packet);
        TarpitReviewer::assertPromptedTimes(1);
        expect($review['structure'])->toBe([
            'mode' => 'measured',
            'reason' => null,
            'analyzer' => 'molly-structure 1',
            'scope_digest' => StructureEvidence::scopeDigest($this->before, $this->after),
            'observations' => 1,
            'omitted' => 0,
            'unmeasured_paths' => [],
            'cited' => [],
        ]);
    });

    it('tells the reviewer to use the observations instead of counting again', function () {
        $instructions = (new TarpitReviewer)->instructions();

        expect($instructions)->toContain('Treat each observation as a measured fact: do not count lines or levels again')
            ->and($instructions)->toContain('A threshold crossing is not a finding by itself.')
            ->and($instructions)->toContain('inspect the files in structure.unmeasured_paths for the same limits yourself');
    });

    it('refuses stale or invalid observations before asking the model', function (string $case, string $code) {
        TarpitReviewer::fake()->preventStrayPrompts();
        $packet = match ($case) {
            'other contents' => observedPacket($this->before, ['app/Greeting.php' => observedLongFunction(46)]),
            'another file' => observedPacket(['app/Other.php' => null], ['app/Other.php' => observedLongFunction()]),
            'full coverage with a reason' => [...$this->packet, 'reason' => 'Partly measured.'],
        };

        expect(fn () => app(ReviewChanges::class)->handle('Return a greeting.', $this->before, $this->after, runSettings(), structure: $packet))
            ->toThrow(RuntimeException::class, $code);
        TarpitReviewer::assertNeverPrompted();
    })->with([
        'measured from other contents' => ['other contents', 'REVIEW_EVIDENCE_STALE'],
        'measured for another file' => ['another file', 'REVIEW_EVIDENCE_INVALID'],
        'claiming full coverage with a reason' => ['full coverage with a reason', 'REVIEW_EVIDENCE_INVALID'],
    ]);

    it('rejects a review that cites an observation it was not given', function (string $case) {
        $finding = match ($case) {
            'fabricated' => observedFinding(['f-0000000000000000']),
            'another file' => observedFinding([$this->packet['observations'][0]['id']], path: 'app/Other.php'),
            'not a string' => observedFinding([7]),
        };
        TarpitReviewer::fake([observedReview([$finding])])->preventStrayPrompts();

        expect(fn () => app(ReviewChanges::class)->handle('Return a greeting.', $this->before, $this->after, runSettings(), structure: $this->packet))
            ->toThrow(RuntimeException::class, 'REVIEW_INVALID');
        TarpitReviewer::assertPromptedTimes(1);
    })->with([
        'a fabricated id' => 'fabricated',
        'a real id in another file' => 'another file',
        'an id that is not a string' => 'not a string',
    ]);

    it('blocks the run on a semantic finding that cites a measured crossing', function () {
        $id = $this->packet['observations'][0]['id'];
        TarpitReviewer::fake([observedReview([observedFinding([$id], 'blocking')])])->preventStrayPrompts();
        $action = app(ReviewChanges::class);

        $review = $action->handle('Return a greeting.', $this->before, ['app/Greeting.php' => observedLongFunction()], runSettings(), structure: $this->packet);

        expect($review['findings'][0]['observations'])->toBe([$id])
            ->and($review['structure']['cited'])->toBe([$id])
            ->and($action->passed($review, $this->after, $this->packet))->toBeFalse()
            ->and($action->passed([...$review, 'findings' => [observedFinding([$id])]], $this->after, $this->packet))->toBeTrue();
    });

    it('reviews unmeasured and says why when no observations are supplied', function () {
        $legacy = observedReview([[...observedFinding([]), 'severity' => 'warning']]);
        unset($legacy['findings'][0]['observations']);
        TarpitReviewer::fake([$legacy])->preventStrayPrompts();

        $review = app(ReviewChanges::class)->handle('Return a greeting.', $this->before, $this->after, runSettings());

        TarpitReviewer::assertPrompted(fn (AgentPrompt $prompt): bool => promptedStructure($prompt->prompt)['mode'] === 'unmeasured'
            && promptedStructure($prompt->prompt)['unmeasured_paths'] === ['app/Greeting.php']);
        expect($review['structure']['mode'])->toBe('unmeasured')
            ->and($review['structure']['reason'])->toBe('No structure observations were supplied, so check F was reviewed from the files alone.')
            ->and($review['findings'][0])->not->toHaveKey('observations');
    });

    it('fails a review recorded against other observations', function () {
        TarpitReviewer::fake([observedReview()])->preventStrayPrompts();
        $action = app(ReviewChanges::class);
        $review = $action->handle('Return a greeting.', $this->before, $this->after, runSettings(), structure: $this->packet);
        $other = observedPacket($this->before, ['app/Greeting.php' => observedLongFunction(50)]);

        expect($action->passed($review, $this->after, $this->packet))->toBeTrue()
            ->and($action->passed($review, $this->after, $other))->toBeFalse()
            ->and($action->passed(observedReview(), $this->after, $this->packet))->toBeTrue();
    });
});

describe('a serial run', function () {
    beforeEach(function () {
        $this->workspace = sys_get_temp_dir().'/molly-observed-'.Str::uuid();
        $this->mollyHome = sys_get_temp_dir().'/molly-observed-home-'.Str::uuid();
        File::ensureDirectoryExists($this->workspace.'/app');
        File::ensureDirectoryExists($this->mollyHome);
        File::put($this->workspace.'/artisan', "<?php\n");
        File::put($this->workspace.'/composer.json', '{"require":{"laravel/framework":"^12.0"}}');
        putenv('MOLLY_HOME='.$this->mollyHome);
        $_ENV['MOLLY_HOME'] = $this->mollyHome;
        File::put($this->workspace.'/app/Greeting.php', "<?php\n\nfunction greeting(): string\n{\n    return 'Hi';\n}\n");
        writeProtectedTest($this->workspace);
        commitGitWorkspace($this->workspace);
        Http::preventStrayRequests();
        config([
            'ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434'],
            'molly.model' => 'local-test-model',
            'molly.parallel_checks' => false,
            'molly-complexity.enabled' => false,
        ]);
    });

    afterEach(function () {
        File::deleteDirectory($this->workspace);
        File::deleteDirectory($this->mollyHome);
        putenv('MOLLY_HOME');
        unset($_ENV['MOLLY_HOME']);
    });

    it('measures the frozen change before the review and records what the reviewer was given', function () {
        $after = observedLongFunction();
        $run = runObserved(['summary' => 'List the parts.', 'files' => [['path' => 'app/Greeting.php', 'content' => $after]]], function (string $prompt): array {
            $id = promptedStructure($prompt)['observations'][0]['id'];

            return observedReview([observedFinding([$id])]);
        });

        $report = Run::findOrFail($run->id)->report;
        $structure = $report['structure'];
        $before = ['app/Greeting.php' => "<?php\n\nfunction greeting(): string\n{\n    return 'Hi';\n}\n"];
        expect($run->status)->toBe('completed', json_encode($report['completion_blockers'] ?? $report['error'] ?? null))
            ->and($structure['mode'])->toBe('measured')
            ->and($structure['status'])->toBe('ok')
            ->and($structure['scope_digest'])->toBe(StructureEvidence::scopeDigest($before, ['app/Greeting.php' => $after]))
            ->and($structure['observations'][0])->toMatchArray(['rule' => 'tarpit.f.function_length', 'symbol' => 'greeting', 'change' => 'introduced'])
            ->and(fileperms($structure['evidence_ref']) & 0777)->toBe(0600)
            ->and(hash_file('sha256', $structure['evidence_ref']))->toBe($structure['evidence_digest'])
            ->and(File::get($structure['evidence_ref']))->not->toContain('part 1')
            ->and($report['review']['structure']['scope_digest'])->toBe($structure['scope_digest'])
            ->and($report['review']['structure']['cited'])->toBe([$structure['observations'][0]['id']])
            ->and($report['verification_outcomes']['tarpit']['state'])->toBe('PASS');
        TarpitReviewer::assertPrompted(fn (AgentPrompt $prompt): bool => promptedStructure($prompt->prompt) === array_intersect_key($structure, array_flip(['version', 'mode', 'reason', 'analyzer', 'scope_digest', 'unmeasured_paths', 'observations', 'omitted'])));
        ChangeWriter::assertPromptedTimes(1);
        TarpitReviewer::assertPromptedTimes(1);

        // The Tarpit receipt's digest covers what the reviewer was given and the saved evidence.
        $receipt = JsonDocument::decode(File::get($this->workspace.'/.molly/receipts/'.$run->id.'/tarpit.json'));
        $payload = ['checks' => $report['review']['checks'], 'findings' => $report['review']['findings'], 'reason' => null, 'structure' => $report['review']['structure'], 'structure_evidence_digest' => $structure['evidence_digest']];
        expect($receipt['evidence_digest'])->toBe(hash('sha256', JsonDocument::encode([...$payload, ...(isset($receipt['context']) ? ['context' => $receipt['context']] : [])])));
    });

    it('keeps the Tarpit gate: a blocking finding on a measured crossing fails the run with passing Pest', function () {
        $run = runObserved(['summary' => 'List the parts.', 'files' => [['path' => 'app/Greeting.php', 'content' => observedLongFunction()]]], function (string $prompt): array {
            return observedReview([observedFinding([promptedStructure($prompt)['observations'][0]['id']], 'blocking')]);
        });

        $report = Run::findOrFail($run->id)->report;
        expect($run->status)->toBe('failed')
            ->and($report['verification_outcomes']['pest']['state'])->toBe('PASS')
            ->and($report['verification_outcomes']['tarpit']['state'])->toBe('FAIL')
            ->and($report['completion_blockers'])->toContain('tarpit');
    });

    it('keeps a run failed on failing Pest whatever the observations say', function () {
        $run = runObserved(['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => "<?php\n\nfunction greeting(): string\n{\n    return 'Hello';\n}\n"]]], observedReview(), ['status' => 'failed', 'tests' => 1, 'failures' => 1]);

        $report = Run::findOrFail($run->id)->report;
        expect($run->status)->toBe('failed')
            ->and($report['structure']['mode'])->toBe('measured')
            ->and($report['structure']['observations'])->toBe([])
            ->and($report['verification_outcomes']['tarpit']['state'])->toBe('PASS')
            ->and($report['completion_blockers'])->toContain('pest');
    });

    it('keeps a run failed on a real failing Pest test, with the observations recorded', function () {
        $workspace = laravelShapedWorkspace();
        File::put($workspace.'/artisan', "<?php\n");
        File::put($workspace.'/composer.json', '{"require":{"laravel/framework":"^12.0"}}');
        File::put($workspace.'/app/greeting.php', "<?php\n\nfunction greeting(): string\n{\n    return 'Hi';\n}\n");
        File::put($workspace.'/tests/Feature/GreetingTest.php', "<?php\n\nrequire_once __DIR__.'/../../app/greeting.php';\n\nit('greets', fn () => expect(greeting())->toBe('Hello'));\n");
        commitGitWorkspace($workspace, 'Add the greeting test');
        ChangeWriter::fake([['summary' => 'List the parts.', 'files' => [['path' => 'app/greeting.php', 'content' => observedLongFunction()]]]])->preventStrayPrompts();
        TarpitReviewer::fake([observedReview()])->preventStrayPrompts();

        try {
            $run = app(RunTask::class)->handle('Return Hello.', $workspace, ['app/greeting.php'], 'tests/Feature/GreetingTest.php', runSettings());

            $report = Run::findOrFail($run->id)->report;
            expect($run->status)->toBe('failed')
                ->and($report['verification']['status'])->toBe('failed', json_encode($report['verification']))
                ->and($report['verification']['failures'])->toBe(1)
                ->and($report['structure']['mode'])->toBe('measured')
                ->and($report['structure']['observations'][0]['change'])->toBe('introduced')
                ->and($report['verification_outcomes']['tarpit']['state'])->toBe('PASS')
                ->and($report['completion_blockers'])->toContain('pest');
            TarpitReviewer::assertPromptedTimes(1);
        } finally {
            File::deleteDirectory($workspace);
        }
    });

    it('tells the reviewer which changed files could not be measured', function () {
        $run = runObserved(['summary' => 'Break the file.', 'files' => [['path' => 'app/Greeting.php', 'content' => "<?php\nif (\n"]]], observedReview());

        $report = Run::findOrFail($run->id)->report;
        expect($report['structure']['mode'])->toBe('partial')
            ->and($report['structure']['unmeasured_paths'])->toBe(['app/Greeting.php'])
            ->and($report['review']['structure']['mode'])->toBe('partial')
            ->and($report['review']['structure']['reason'])->toBe('1 of 1 files could not be measured by every rule.');
        TarpitReviewer::assertPrompted(fn (AgentPrompt $prompt): bool => promptedStructure($prompt->prompt)['unmeasured_paths'] === ['app/Greeting.php']);
    });

    it('reviews unmeasured, and says why, when the evidence cannot be saved', function () {
        ChangeWriter::fake([function () {
            $run = Run::query()->latest()->firstOrFail();
            File::ensureDirectoryExists(storage_path('molly/'.$run->id));
            File::put(storage_path('molly/'.$run->id.'/structure'), 'not a directory');

            return ['summary' => 'List the parts.', 'files' => [['path' => 'app/Greeting.php', 'content' => observedLongFunction()]]];
        }])->preventStrayPrompts();
        TarpitReviewer::fake([observedReview()])->preventStrayPrompts();
        $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);

        $run = app(RunTask::class)->handle('Return a greeting.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());

        $report = Run::findOrFail($run->id)->report;
        expect($report['structure'])->toMatchArray(['mode' => 'unmeasured', 'observations' => [], 'evidence_ref' => null, 'evidence_digest' => null])
            ->and($report['structure']['reason'])->toStartWith('Structure evidence could not be saved:')
            ->and($report['review']['structure']['mode'])->toBe('unmeasured')
            ->and($run->status)->toBe('completed');
    });

    it('fails the run when the workspace changes during the review, with evidence of the frozen files', function () {
        $after = observedLongFunction();
        $run = runObserved(['summary' => 'List the parts.', 'files' => [['path' => 'app/Greeting.php', 'content' => $after]]], function (string $prompt): array {
            File::put(test()->workspace.'/app/Greeting.php', "<?php\n// edited during review\n");

            return observedReview();
        });

        $report = Run::findOrFail($run->id)->report;
        $before = ['app/Greeting.php' => "<?php\n\nfunction greeting(): string\n{\n    return 'Hi';\n}\n"];
        expect($run->status)->toBe('failed')
            ->and($report['error'])->toStartWith('WORKSPACE_CHANGED')
            ->and($report['structure']['scope_digest'])->toBe(StructureEvidence::scopeDigest($before, ['app/Greeting.php' => $after]));
    });
});
