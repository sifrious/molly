<?php

use Illuminate\Support\Facades\Http;
use Sifrious\Molly\Actions\GenerateChanges;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\RejectedProposal;

const GREETING_PREFIX = 'GENERATION_INVALID: The model did not return a valid change proposal: ';

function generateProposal(array $proposal, array $files = ['app/Greeting.php' => null]): array
{
    Http::preventStrayRequests();
    ChangeWriter::fake([$proposal])->preventStrayPrompts();

    return app(GenerateChanges::class)->handle('Add a greeting.', $files, 'tests/GreetingTest.php', runSettings());
}

function rejectProposal(array $proposal, array $files = ['app/Greeting.php' => null]): RejectedProposal
{
    try {
        generateProposal($proposal, $files);
    } catch (RejectedProposal $exception) {
        return $exception;
    }

    test()->fail('The proposal was accepted.');
}

it('names the missing summary in the validation error', function (): void {
    $proposal = ['files' => [['path' => 'app/Greeting.php', 'content' => '<?php']]];

    expect(fn () => generateProposal($proposal))
        ->toThrow(RuntimeException::class, GREETING_PREFIX.'The summary field is required.');
});

it('names an empty files list in the validation error', function (): void {
    expect(fn () => generateProposal(['summary' => 'Nothing.', 'files' => []]))
        ->toThrow(RuntimeException::class, GREETING_PREFIX.'The files field is required.');
});

it('names a file without content in the validation error', function (): void {
    $proposal = ['summary' => 'Greet.', 'files' => [['path' => 'app/Greeting.php']]];

    expect(fn () => generateProposal($proposal))
        ->toThrow(RuntimeException::class, GREETING_PREFIX.'The files.0.content field must be present.');
});

it('names a file without a path in the validation error', function (): void {
    $proposal = ['summary' => 'Greet.', 'files' => [['content' => '<?php']]];

    expect(fn () => generateProposal($proposal))
        ->toThrow(RuntimeException::class, GREETING_PREFIX.'The files.0.path field is required.');
});

it('names a repeated path in the validation error', function (): void {
    $proposal = ['summary' => 'Greet.', 'files' => [
        ['path' => 'app/Greeting.php', 'content' => '<?php'],
        ['path' => 'app/Greeting.php', 'content' => '<?php return 1;'],
    ]];

    expect(fn () => generateProposal($proposal))
        ->toThrow(RuntimeException::class, GREETING_PREFIX.'The files.0.path field has a duplicate value. The files.1.path field has a duplicate value.');
});

it('names the proposed path that is outside the allowed paths', function (): void {
    $proposal = ['summary' => 'Also edit env.', 'files' => [
        ['path' => 'app/Greeting.php', 'content' => '<?php'],
        ['path' => 'config/secrets.php', 'content' => '<?php return [];'],
    ]];

    expect(fn () => generateProposal($proposal))
        ->toThrow(RuntimeException::class, 'GENERATION_INVALID: The model proposed a file outside the allowed paths: config/secrets.php.');
});

it('records a digest and sizes for a rejected proposal without its contents', function (): void {
    $proposal = ['summary' => 'Also edit env.', 'files' => [
        ['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";'],
        ['path' => 'config/secrets.php', 'content' => 'SECRET_BODY'],
    ]];

    $exception = rejectProposal($proposal);

    expect($exception->getMessage())->toStartWith('GENERATION_INVALID:')
        ->and($exception->summary)->toBe([
            'sha256' => hash('sha256', json_encode($proposal, JSON_THROW_ON_ERROR)),
            'files' => [
                ['path' => 'app/Greeting.php', 'bytes' => 21],
                ['path' => 'config/secrets.php', 'bytes' => 11],
            ],
        ])
        ->and(json_encode($exception->summary))->not->toContain('SECRET_BODY');
});

it('keeps a summary for a proposal that fails validation', function (): void {
    $proposal = ['files' => [['path' => 'app/Greeting.php', 'content' => '<?php']]];

    $exception = rejectProposal($proposal);

    expect($exception->getMessage())->toBe(GREETING_PREFIX.'The summary field is required.')
        ->and($exception->summary)->toBe([
            'sha256' => hash('sha256', json_encode($proposal, JSON_THROW_ON_ERROR)),
            'files' => [['path' => 'app/Greeting.php', 'bytes' => 5]],
        ]);
});

it('reports null path and size for a file entry that is not shaped as a file', function (): void {
    $proposal = ['summary' => 'Greet.', 'files' => ['app/Greeting.php']];

    $exception = rejectProposal($proposal);

    expect($exception->summary['files'])->toBe([['path' => null, 'bytes' => null]]);
});
