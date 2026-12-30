<?php

use Illuminate\Support\Facades\File;
use Symfony\Component\Process\Process;

// Acceptance check M01.2: bin/molly-doc-examples runs the documented commands and records each exit code.

function docExamples(?string $root, string ...$arguments): Process
{
    $process = new Process(
        ['python3', dirname(__DIR__, 2).'/bin/molly-doc-examples', ...$arguments],
        env: $root === null ? null : ['MOLLY_DOC_EXAMPLES_ROOT' => $root],
    );
    $process->run();

    return $process;
}

/** A small documentation tree with its own plan, so the runner executes harmless commands. */
function docExamplesFixture(array $steps, ?string $page = null): string
{
    $root = sys_get_temp_dir().'/molly-doc-examples-'.bin2hex(random_bytes(6));
    File::ensureDirectoryExists($root.'/docs/acceptance');
    File::put($root.'/README.md', $page ?? implode("\n", [
        '# Example',
        '',
        '```bash',
        '# A comment is not a command.',
        'echo made > made.txt',
        'sh -c "echo refused; exit 3"',
        'install-thing --from \\',
        '  ~/somewhere',
        'download-model',
        '```',
        '',
        '```php',
        'exit(1);',
        '```',
        '',
        '    ```bash',
        '    open-the-app',
        '    ```',
        '',
    ]));
    File::put($root.'/docs/acceptance/examples.json', json_encode([
        'schema' => 'molly.doc-examples/1',
        'sources' => ['README.md'],
        'cwd' => 'app',
        'setup' => [['command' => 'mkdir app', 'exit' => 0]],
        'steps' => $steps,
    ]));

    return $root;
}

function docExampleSteps(int $refusedExit = 3): array
{
    return [
        ['source' => 'README.md', 'command' => 'echo made > made.txt', 'exit' => 0],
        ['source' => 'README.md', 'command' => 'sh -c "echo refused; exit 3"', 'exit' => $refusedExit],
        ['source' => 'README.md', 'command' => 'install-thing --from ~/somewhere', 'run' => 'test -n {candidate}', 'exit' => 0],
        ['source' => 'README.md', 'command' => 'download-model', 'run' => 'true', 'exit' => 0, 'requires' => 'model-download', 'requires_reason' => 'downloads a model'],
        ['source' => 'README.md', 'command' => 'open-the-app', 'not_run' => 'A person opens the app.'],
    ];
}

function docExampleRecords(string $work): array
{
    return array_map(fn (string $line) => json_decode($line, true), file($work.'/evidence/examples.jsonl', FILE_IGNORE_NEW_LINES));
}

afterEach(function () {
    foreach (glob(sys_get_temp_dir().'/molly-doc-examples-*') as $directory) {
        File::deleteDirectory($directory);
    }
});

it('has one planned step for every fenced command in the README and the QuickStarts', function () {
    $check = docExamples(null, '--check');
    $plan = json_decode(file_get_contents(dirname(__DIR__, 2).'/docs/acceptance/examples.json'), true);

    expect($check->getExitCode())->toBe(0, $check->getOutput().$check->getErrorOutput())
        ->and($plan['sources'])->toBe(['README.md', 'docs/quickstart-standalone.md', 'docs/quickstart-bloom.md'])
        ->and(array_column($plan['steps'], 'run'))->toContain(
            'composer config repositories.molly-candidate artifact {candidate}',
            'composer require --dev sifrious/molly:{version}',
        );
});

it('fails the check when an example has no step or a step names a removed command, and runs nothing', function () {
    $root = docExamplesFixture([
        ['source' => 'README.md', 'command' => 'echo made > made.txt', 'exit' => 0],
        ['source' => 'README.md', 'command' => 'echo removed-from-the-page', 'exit' => 0],
    ], "```bash\necho made > made.txt\necho new-example\n```\n");

    $check = docExamples($root, '--check');
    $run = docExamples($root, '--work', $root.'/work');

    expect($check->getExitCode())->toBe(1)
        ->and($check->getOutput())->toContain('README.md:3: 1 documented, 0 in the plan: echo new-example')
        ->toContain('the plan names a command the page no longer contains: echo removed-from-the-page')
        ->and($run->getExitCode())->toBe(2)
        ->and(is_dir($root.'/work'))->toBeFalse();
});

it('records the exit code of each example and reports a step that did not run as NOT_RUN', function () {
    $root = docExamplesFixture(docExampleSteps());
    $work = $root.'/work';

    $run = docExamples($root, '--work', $work);
    $records = docExampleRecords($work);
    $steps = array_values(array_filter($records, fn (array $record) => $record['source'] === 'README.md'));

    expect($run->getExitCode())->toBe(3, $run->getOutput().$run->getErrorOutput())
        ->and($run->getOutput())->toContain('2 exited as documented, 0 did not, 3 not run.')
        ->and(trim(file_get_contents($work.'/app/made.txt')))->toBe('made')
        ->and($records[0])->toMatchArray(['source' => 'harness', 'command' => 'mkdir app', 'outcome' => 'PASS'])
        ->and(array_column($steps, 'outcome'))->toBe(['PASS', 'PASS', 'NOT_RUN', 'NOT_RUN', 'NOT_RUN'])
        ->and(array_column($steps, 'exit'))->toBe([0, 3, null, null, null])
        ->and(array_column($steps, 'line'))->toBe([5, 6, 7, 9, 17])
        ->and($steps[1])->toMatchArray(['check' => 'M01.2', 'expected_exit' => 3, 'output_tail' => "refused\n"])
        ->and($steps[2]['reason'])->toBe('no value for {candidate}; pass --set')
        ->and($steps[3]['reason'])->toBe('needs --allow model-download: downloads a model')
        ->and($steps[4]['reason'])->toBe('A person opens the app.')
        ->and(array_unique(array_column($records, 'run_id')))->toHaveCount(1)
        ->and(file_get_contents($work.'/evidence/examples.log'))
        ->toContain('check M01.2', 'run '.$records[0]['run_id'], '$ sh -c "echo refused; exit 3"', "refused\n", '[exit 3, ');
});

it('runs the steps that need a value or permission once --set and --allow supply them', function () {
    $root = docExamplesFixture(array_slice(docExampleSteps(), 0, 4), "```bash\necho made > made.txt\nsh -c \"echo refused; exit 3\"\ninstall-thing --from ~/somewhere\ndownload-model\n```\n");

    $run = docExamples($root, '--work', $root.'/work', '--set', 'candidate=/tmp/candidate', '--allow', 'model-download');
    $steps = array_slice(docExampleRecords($root.'/work'), 1);

    expect($run->getExitCode())->toBe(0, $run->getOutput().$run->getErrorOutput())
        ->and(array_column($steps, 'outcome'))->toBe(['PASS', 'PASS', 'PASS', 'PASS'])
        ->and($steps[2])->toMatchArray(['command' => 'install-thing --from ~/somewhere', 'ran' => 'test -n /tmp/candidate']);
});

it('fails when an example exits with a code the documentation does not promise', function () {
    $root = docExamplesFixture(docExampleSteps(refusedExit: 0));

    $run = docExamples($root, '--work', $root.'/work');
    $refused = docExampleRecords($root.'/work')[2];

    expect($run->getExitCode())->toBe(1, $run->getOutput().$run->getErrorOutput())
        ->and($refused)->toMatchArray(['outcome' => 'FAIL', 'exit' => 3, 'expected_exit' => 0, 'reason' => 'exit 3, documented 0'])
        ->and($run->getOutput())->toContain('1 exited as documented, 1 did not, 3 not run.');
});

it('refuses to reuse a work directory, so one attempt never overwrites another', function () {
    $root = docExamplesFixture(docExampleSteps());
    File::ensureDirectoryExists($root.'/work');

    $run = docExamples($root, '--work', $root.'/work');

    expect($run->getExitCode())->toBe(2)
        ->and($run->getErrorOutput())->toContain('exists. Name a new directory.');
});
