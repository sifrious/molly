<?php

use Sifrious\Molly\Journal\JournalRenderer;

it('renders a task journal as pure Markdown with quoted untrusted content', function () {
    $renderer = new JournalRenderer;
    $markdown = $renderer->renderTask([
        'id' => 'task-1',
        'nickname' => 'Demo',
        'status' => 'open',
        'created_at' => '2026-09-22T00:00:00+00:00',
        'updated_at' => '2026-09-22T01:00:00+00:00',
        'stop_requested_at' => 'No',
        'test_path' => 'tests/DemoTest.php',
        'allow_test_edits' => false,
        'test_digest' => 'deadbeef',
        'paths' => ['app/Demo.php'],
        'prompt' => "Do *stuff*\nwith <script>",
        'runs' => [[
            'id' => 'run-1',
            'status' => 'failed',
            'created_at' => '2026-09-22T00:30:00+00:00',
            'updated_at' => '2026-09-22T00:45:00+00:00',
            'report' => [
                'summary' => 'Needs work',
                'verification' => ['status' => 'failed', 'tests' => 1, 'failures' => 1],
                'verification_receipts' => [['verifier' => 'pest', 'state' => 'fail', 'evidence_digest' => 'abc']],
                'review' => [
                    'status' => 'review_required',
                    'checks' => ['A' => ['status' => 'pass'], 'B' => ['status' => 'fail', 'evidence' => 'leak']],
                    'findings' => [],
                ],
                'complexity_before' => ['status' => 'ok'],
                'complexity_after' => ['status' => 'ok'],
            ],
        ]],
    ]);

    expect($markdown)->toContain('# Task journal')
        ->and($markdown)->toContain('- Task UUID: task\-1')
        ->and($markdown)->toContain('## Editable files')
        ->and($markdown)->toContain('### Attempt 1')
        ->and($markdown)->toContain('#### Pest verification')
        ->and($markdown)->toContain('#### Verification receipts')
        ->and($markdown)->toContain('#### Tarpit review')
        ->and($markdown)->toContain('- A: pass')
        ->and($markdown)->toContain('#### Clever measurements')
        ->and($markdown)->toContain('> Do \\*stuff\\*')
        ->and($markdown)->toContain('&lt;script&gt;');
});

it('quotes non-string untrusted values as not recorded', function () {
    expect((new JournalRenderer)->quote(null))->toBe('> Not recorded');
});

it('renders project chronology and preserves user glossary text outside markers', function () {
    $renderer = new JournalRenderer;
    $project = $renderer->renderProject([
        ['kind' => 'task', 'id' => 't1', 'nickname' => 'One', 'status' => 'open', 'prompt' => 'hello'],
    ]);
    expect($project)->toContain('# Project journal')
        ->and($project)->toContain('It shows the records as they were when `php artisan molly:journal --project` last ran.')
        ->and($renderer->renderProject([]))->toContain("last ran. Run the command again to refresh it.\n\nNo tasks recorded.")
        ->and($project)->toContain('## Task created')
        ->and($project)->toContain('> hello');

    $existing = "# Project glossary\n\nMy custom term.\n\n<!-- molly:glossary:start -->\nold\n<!-- molly:glossary:end -->\n";
    $updated = $renderer->replaceManagedGlossary($existing);
    expect($updated)->toContain('My custom term.')
        ->and($updated)->toContain('## Molly terms')
        ->and($updated)->not->toContain('\nold\n');
});

it('rejects incomplete glossary markers', function () {
    $renderer = new JournalRenderer;
    expect(fn () => $renderer->replaceManagedGlossary('<!-- molly:glossary:start --> only'))
        ->toThrow(RuntimeException::class, 'JOURNAL_WRITE_FAILED:');
});

it('keeps untrusted markdown and html inert through escape and quote', function () {
    $renderer = new JournalRenderer;
    $payload = implode("\n", [
        '<script>alert(1)</script>',
        '![img](javascript:alert(1))',
        '[click](javascript:void(0))',
        '# Forged heading',
        '```',
        'fence break',
        '```',
        '<img src=x onerror=alert(1)>',
    ]);

    $escaped = $renderer->escape($payload);
    $quoted = $renderer->quote($payload);

    expect($escaped)->not->toContain('<script>')
        ->and($escaped)->toContain('&lt;script&gt;')
        ->and($escaped)->toContain('\\#')
        ->and($escaped)->toContain('\\`')
        ->and($quoted)->toStartWith('> ')
        ->and($quoted)->not->toContain("\n# ")
        ->and($quoted)->not->toContain('<img')
        ->and($quoted)->toContain('javascript'); // text may remain but is escaped/quoted

    foreach (explode("\n", $quoted) as $line) {
        expect($line)->toStartWith('> ');
    }
});

it('writes Clever warnings, limitations, and scan failure details to the journal', function () {
    $renderer = new JournalRenderer;
    $probe = [
        'key' => 'c3', 'name' => 'The lonely files', 'status' => 'ok', 'metrics' => ['lonely_total' => 2],
        'warnings' => ['The shallow clone contains partial history'],
        'caveats' => ['Git history must be available in the measured workspace'],
    ];

    $markdown = implode("\n", $renderer->measurements([
        'complexity_before' => ['status' => 'error', 'probes' => [], 'reason' => 'clever_scan_failed', 'detail' => 'The report directory is not writable'],
        'complexity_after' => ['status' => 'ok', 'probes' => [$probe, [...$probe, 'status' => 'error', 'skip_reason' => 'Git log failed']]],
    ]));

    expect($markdown)->toContain('- Before changes: error')
        ->and($markdown)->toContain('> '.$renderer->escape('clever_scan_failed'))
        ->and($markdown)->toContain('> The report directory is not writable')
        ->and($markdown)->toContain('  - Warning: The shallow clone contains partial history')
        ->and($markdown)->toContain('> Git log failed')
        ->and($markdown)->toContain("Limitations of these measurements:\n\n- The lonely files: Git history must be available in the measured workspace")
        ->and(substr_count($markdown, 'Git history must be available in the measured workspace'))->toBe(1);
});
