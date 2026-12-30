<?php

/*
 * Negative control M11.3 of MME-5885: wrong expected output.
 *
 * VerifyChanges::handle() returns the reason 'tests_failed' when the JUnit file counts a failed
 * test, even if Pest printed OK and exited 0. The control copies the package to a scratch folder,
 * removes the failure count from that decision, and runs the one test in
 * tests/Feature/VerificationTest.php that expects 'tests_failed'. The broken action still returns
 * status 'failed', with the reason 'false_green', so only the assertion on the reason can catch the
 * fault. That test must fail on that expectation, not on a crash. The control then restores the
 * file and the same command must pass.
 *
 * Set MOLLY_NEG3_LOG to a file path to keep the log of both runs as neg-3.log.
 */

use Illuminate\Filesystem\Filesystem;
use Symfony\Component\Process\Process;

const NEG3_SOURCE = 'src/Actions/VerifyChanges.php';
const NEG3_TEST_FILE = 'tests/Feature/VerificationTest.php';
const NEG3_TEST = 'fails when Pest exits successfully despite failing JUnit counts';
const NEG3_CORRECT = "\$report['failures'] > 0 || \$report['errors'] > 0 => 'tests_failed',";
const NEG3_FAULT = "\$report['errors'] > 0 => 'tests_failed',";

/**
 * Copies the package so that the copy autoloads its own src and tests. Composer and Pest find the
 * package root from the real path of their own files, so those folders are copied and every other
 * vendor package is linked.
 */
function neg3Copy(): string
{
    $root = dirname(__DIR__, 2);
    $copy = sys_get_temp_dir().'/molly-neg-3-'.bin2hex(random_bytes(6));
    $files = new Filesystem;
    mkdir($copy.'/vendor', 0755, true);

    foreach (['src', 'tests', 'config', 'database', 'resources', 'routes', 'contracts'] as $directory) {
        $files->copyDirectory($root.'/'.$directory, $copy.'/'.$directory);
    }
    foreach (['composer.json', 'phpunit.xml', 'vendor/autoload.php'] as $file) {
        copy($root.'/'.$file, $copy.'/'.$file);
    }
    foreach (scandir($root.'/vendor') as $entry) {
        if (in_array($entry, ['.', '..', 'autoload.php'], true)) {
            continue;
        }
        if (in_array($entry, ['bin', 'composer', 'pestphp'], true)) {
            $files->copyDirectory($root.'/vendor/'.$entry, $copy.'/vendor/'.$entry);
        } else {
            symlink($root.'/vendor/'.$entry, $copy.'/vendor/'.$entry);
        }
    }

    return $copy;
}

/**
 * @return array{exit: int|null, output: string, cases: list<array{name: string, failures: list<string>, errors: int}>, log: string}
 */
function neg3Run(string $copy, string $label): array
{
    $junit = $copy.'/junit-'.$label.'.xml';
    $command = [PHP_BINARY, 'vendor/bin/pest', '--colors=never', '--log-junit', $junit, '--filter', NEG3_TEST, NEG3_TEST_FILE];
    $started = date(DATE_ATOM);
    $process = new Process($command, $copy);
    $process->setTimeout(600);
    $process->run();
    $output = $process->getOutput().$process->getErrorOutput();

    $cases = [];
    if (is_file($junit)) {
        $document = new DOMDocument;
        $document->load($junit);
        $xpath = new DOMXPath($document);
        foreach ($xpath->query('//testcase') as $case) {
            $cases[] = [
                'name' => $case->getAttribute('name'),
                'failures' => array_map(fn (DOMNode $failure): string => $failure->textContent, iterator_to_array($xpath->query('failure', $case))),
                'errors' => $xpath->query('error', $case)->length,
            ];
        }
    }

    return [
        'exit' => $process->getExitCode(),
        'output' => $output,
        'cases' => $cases,
        'log' => implode("\n", [
            "== {$label}",
            'command: '.implode(' ', array_map('escapeshellarg', $command)),
            'cwd: '.$copy,
            'started: '.$started,
            'ended: '.date(DATE_ATOM),
            'exit code: '.var_export($process->getExitCode(), true),
            'sha256 of '.NEG3_SOURCE.': '.hash_file('sha256', $copy.'/'.NEG3_SOURCE),
            'output:',
            $output,
        ]),
    ];
}

test('M11.3 a wrong verification result fails the test that expects tests_failed, and the restored copy passes', function () {
    $root = dirname(__DIR__, 2);
    $copy = neg3Copy();
    $source = $copy.'/'.NEG3_SOURCE;
    $original = file_get_contents($source);
    $runId = 'neg-3-'.gmdate('Ymd\THis\Z').'-'.bin2hex(random_bytes(3));
    $git = new Process(['git', 'rev-parse', 'HEAD'], $root);
    $commit = $git->run() === 0 ? trim($git->getOutput()) : 'unavailable';

    try {
        expect(substr_count($original, NEG3_CORRECT))->toBe(1);
        file_put_contents($source, str_replace(NEG3_CORRECT, NEG3_FAULT, $original));
        $broken = neg3Run($copy, 'fault-introduced');

        file_put_contents($source, $original);
        $restored = neg3Run($copy, 'restored');

        if (is_string($path = getenv('MOLLY_NEG3_LOG')) && $path !== '') {
            file_put_contents($path, implode("\n", [
                'check: MME-5885 M11.3, negative control: wrong expected output (MME-6374)',
                'run id: '.$runId,
                'commit: '.$commit,
                'php: '.PHP_VERSION.' on '.PHP_OS_FAMILY.' '.php_uname('r').' '.php_uname('m'),
                'fault: in '.NEG3_SOURCE.' replace "'.NEG3_CORRECT.'" with "'.NEG3_FAULT.'"',
                'expected: fault-introduced exits 1 with one failed assertion (expected negative-control failure); restored exits 0',
                $broken['log'],
                $restored['log'],
                'outcome: '.($broken['exit'] === 1 && $restored['exit'] === 0 ? 'PASS' : 'FAIL'),
                '',
            ]));
        }

        // The mutated copy runs exactly the named test, and it fails on its expectation.
        expect($broken['exit'])->toBe(1, $broken['output'])
            ->and($broken['cases'])->toHaveCount(1)
            ->and($broken['cases'][0]['name'])->toContain(NEG3_TEST)
            ->and($broken['cases'][0]['errors'])->toBe(0)
            ->and($broken['cases'][0]['failures'])->toHaveCount(1)
            ->and($broken['cases'][0]['failures'][0])->toContain("Failed asserting that an array has a key 'reason' with the value 'false_green'")
            ->and($broken['cases'][0]['failures'][0])->toContain(NEG3_TEST_FILE)
            ->and($broken['output'])->toContain("-'tests_failed'");

        // The same command passes once the file is restored, so the fault caused the failure.
        expect(file_get_contents($source))->toBe(file_get_contents($root.'/'.NEG3_SOURCE))
            ->and($restored['exit'])->toBe(0, $restored['output'])
            ->and($restored['cases'])->toHaveCount(1)
            ->and($restored['cases'][0]['name'])->toContain(NEG3_TEST)
            ->and($restored['cases'][0]['failures'])->toBe([])
            ->and($restored['cases'][0]['errors'])->toBe(0);
    } finally {
        (new Filesystem)->deleteDirectory($copy);
    }
});
