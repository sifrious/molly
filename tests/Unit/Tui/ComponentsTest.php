<?php

use Sifrious\Molly\Console\Tui\Callout;
use Sifrious\Molly\Console\Tui\Divider;
use Sifrious\Molly\Console\Tui\Palette;
use Sifrious\Molly\Console\Tui\Panel;
use Sifrious\Molly\Console\Tui\PathScrubber;
use Sifrious\Molly\Console\Tui\Profile;
use Sifrious\Molly\Console\Tui\Status;
use Sifrious\Molly\Console\Tui\StatusRow;
use Sifrious\Molly\Console\Tui\Step;
use Sifrious\Molly\Console\Tui\Steps;
use Sifrious\Molly\Console\Tui\Summary;
use Sifrious\Molly\Console\Tui\Text;
use Sifrious\Molly\Console\Tui\Tui;
use Sifrious\Molly\Console\Tui\Wordmark;
use Sifrious\Molly\Console\Tui\WrappedTable;
use Symfony\Component\Console\Output\BufferedOutput;

/** Content widths for a terminal of 40, 60, 80 and 98 columns (the widest is capped): two columns go to the margin. */
const TUI_WIDTHS = [38, 58, 78, 96];

/** @param  list<string>  $lines */
function tuiPlain(array $lines): string
{
    return implode("\n", array_map(Text::strip(...), $lines));
}

/**
 * Every word of every source string must still be in the output, whole. A word broken across
 * two lines would be missing here.
 *
 * @param  list<string>  $lines
 * @param  list<string>  $sources
 */
function expectWordsIntact(array $lines, array $sources): void
{
    $words = [];
    foreach ($lines as $line) {
        foreach (preg_split('/\s+/', Text::strip($line), -1, PREG_SPLIT_NO_EMPTY) as $word) {
            $words[$word] = true;
        }
    }
    foreach ($sources as $source) {
        foreach (preg_split('/\s+/', $source, -1, PREG_SPLIT_NO_EMPTY) as $word) {
            expect($words)->toHaveKey($word);
        }
    }
}

/** Lines may run past the width only when a single word is longer than the width. */
function expectLinesFit(array $lines, int $width): void
{
    foreach ($lines as $line) {
        $plain = Text::strip($line);
        $longestWord = Text::longestWord($plain);
        expect(Text::width($plain))->toBeLessThanOrEqual(max($width, $longestWord + 2));
    }
}

const TUI_SENTENCE = 'Molly has not contacted the local model yet, so it cannot say that the model works on this host.';

describe('Text', function (): void {
    it('wraps at word boundaries and keeps newlines', function (): void {
        expect(Text::wrap('one two three four', 9))->toBe(['one two', 'three', 'four'])
            ->and(Text::wrap("first line\nsecond line", 40))->toBe(['first line', 'second line'])
            ->and(Text::wrap('', 10))->toBe([''])
            ->and(Text::wrap('  spaced   out  ', 40))->toBe(['spaced out']);
    });

    it('leaves a word longer than the width whole', function (): void {
        $hash = str_repeat('ab', 32);

        expect(Text::wrap("hash $hash end", 20))->toBe(['hash', $hash, 'end']);
    });

    it('measures visible columns and ignores styling', function (): void {
        $styled = (new Palette(true))->bold('abc').(new Palette(true))->fail('de');

        expect(Text::width($styled))->toBe(5)
            ->and(Text::strip($styled))->toBe('abcde')
            ->and(Text::pad($styled, 8))->toBe($styled.'   ')
            ->and(Text::longestWord('a longer-word b'))->toBe(11);
    });
});

describe('Palette', function (): void {
    it('returns plain text when color is off', function (): void {
        $palette = new Palette(false);

        expect($palette->bold('x'))->toBe('x')
            ->and($palette->gradient('MOLLY'))->toBe('MOLLY')
            ->and($palette->pass('ok'))->toBe('ok');
    });

    it('colors with 256 colors by default and truecolor when the terminal reports it', function (): void {
        $indexed = (new Palette(true, false))->gradient('AB');
        $truecolor = (new Palette(true, true))->gradient('AB');

        expect($indexed)->toContain("\e[1;38;5;")->and($indexed)->not->toContain('38;2;')
            ->and($truecolor)->toContain('38;2;34;211;238')
            ->and($truecolor)->toContain('38;2;217;70;239')
            ->and(Text::strip($indexed))->toBe('AB');
    });

    it('gives each status its own glyph so meaning does not depend on color', function (): void {
        $glyphs = array_map(fn (Status $status): string => $status->glyph(), Status::cases());

        expect(array_unique($glyphs))->toHaveCount(count(Status::cases()))
            ->and(Status::fromCheck('passed'))->toBe(Status::Pass)
            ->and(Status::fromCheck('failed'))->toBe(Status::Fail)
            ->and(Status::fromCheck('unknown'))->toBe(Status::Warn);
    });
});

describe('Wordmark', function (): void {
    it('draws four rows of the same art at every supported width', function (int $width): void {
        $lines = Wordmark::render(Profile::pretty($width, color: false));

        expect(array_slice($lines, 0, 4))->toHaveCount(4)
            ->and(Wordmark::width())->toBeLessThanOrEqual($width)
            ->and($lines[0])->toBe(' __  __    ___    _      _     __   __')
            ->and($lines[3])->toBe('|_|  |_|  \___/  |____| |____|   |_|')
            ->and(implode(' ', array_slice($lines, 5)))->toBe(Wordmark::TAGLINE);
        expectLinesFit($lines, $width);
    })->with(TUI_WIDTHS);

    it('colors the art without changing its characters', function (): void {
        $plain = Wordmark::render(Profile::pretty(78, color: false));
        $colored = Wordmark::render(Profile::pretty(78, color: true));

        expect($colored[0])->toContain("\e[")
            ->and(array_map(Text::strip(...), $colored))->toBe($plain);
    });

    it('has a one-line header for report commands', function (): void {
        expect(Text::strip(Wordmark::header(Profile::pretty(78), 'preflight')))->toBe('MOLLY / preflight');
    });
});

describe('Divider', function (): void {
    it('fills the width with and without a label', function (int $width): void {
        $labeled = Divider::render(Profile::pretty($width, color: false), 'Checks');
        $plain = Divider::render(Profile::pretty($width, color: false));

        expect(Text::width($labeled[0]))->toBe($width)
            ->and($labeled[0])->toStartWith('── Checks ─')
            ->and(Text::width($plain[0]))->toBe($width);
    })->with(TUI_WIDTHS);
});

describe('StatusRow', function (): void {
    function tuiRows(): array
    {
        return [
            new StatusRow(Status::Pass, 'Run history', 'Task and run history are ready.'),
            new StatusRow(Status::Warn, 'Agent', TUI_SENTENCE, 'agent_unverified'),
            new StatusRow(Status::Fail, 'Local provider and model', 'Set MOLLY_LOCAL_MODEL to a name from ollama list.', 'model_not_configured'),
        ];
    }

    it('lines rows up in two columns when the width allows', function (): void {
        $lines = StatusRow::list(Profile::pretty(78, color: false), tuiRows());

        expect($lines[0])->toStartWith('✓ Run history ')->toEndWith('  Task and run history are ready.')
            ->and($lines[1])->toStartWith('! Agent')
            ->and(implode("\n", $lines))->toContain('agent_unverified')
            ->and(implode("\n", $lines))->toContain('✗ Local provider and model');
    });

    it('never breaks a word or overruns the width', function (int $width): void {
        $lines = StatusRow::list(Profile::pretty($width, color: false), tuiRows());

        expectLinesFit($lines, $width);
        expectWordsIntact($lines, [TUI_SENTENCE, 'agent_unverified', 'Local provider and model', 'model_not_configured']);
    })->with(TUI_WIDTHS);

    it('stacks the detail under the label at the narrowest width', function (): void {
        $lines = StatusRow::list(Profile::pretty(38, color: false), tuiRows());

        expect($lines[0])->toBe('✓ Run history')
            ->and($lines[1])->toBe('  Task and run history are ready.');
    });

    it('returns nothing for no rows', function (): void {
        expect(StatusRow::list(Profile::pretty(), []))->toBe([]);
    });
});

describe('Panel', function (): void {
    function tuiPanelRows(): array
    {
        return [
            ['Task', 'demo-greeting'],
            ['Request', 'Return Hello from the greeting helper, then run the protected Pest test.'],
            ['Protected Pest test', 'tests/Feature/GreetingTest.php', Status::Info],
        ];
    }

    it('aligns keys and wraps values beside them', function (): void {
        $lines = Panel::render(Profile::pretty(78, color: false), tuiPanelRows());

        expect($lines[0])->toBe('Task                 demo-greeting')
            ->and(implode("\n", $lines))->toContain('Protected Pest test  tests/Feature/GreetingTest.php');
    });

    it('stacks values under their keys when the value column would be too narrow', function (): void {
        $lines = Panel::render(Profile::pretty(38, color: false), tuiPanelRows());

        expect($lines[0])->toBe('Task')->and($lines[1])->toBe('  demo-greeting');
    });

    it('keeps every word whole at every width and prints a title', function (int $width): void {
        $lines = Panel::render(Profile::pretty($width, color: false), tuiPanelRows(), 'Demo task');

        expect($lines[0])->toBe('Demo task');
        expectLinesFit($lines, $width);
        expectWordsIntact($lines, ['Return Hello from the greeting helper, then run the protected Pest test.', 'tests/Feature/GreetingTest.php', 'Protected Pest test']);
    })->with(TUI_WIDTHS);

    it('colors a value by its status', function (): void {
        $lines = Panel::render(Profile::pretty(78, color: true), [['Memory', 'unknown: no reading', Status::Warn]]);

        expect($lines[0])->toContain("\e[33munknown: no reading");
    });
});

describe('WrappedTable', function (): void {
    function tuiTable(): array
    {
        return [
            ['Term', 'Definition'],
            [
                ['Task', 'A saved request, editable file scope, and required Pest test. The UUID stays the same when its nickname changes.'],
                ['Tarpit review', 'Seven checks, A through G, with evidence and findings for the supplied files.'],
            ],
        ];
    }

    it('keeps a table that fits on one line per row', function (): void {
        $lines = WrappedTable::render(Profile::pretty(96, color: false), ['Check', 'Status'], [['Pest', 'passed'], ['Git', 'failed']]);

        expect($lines)->toBe([
            'Check  Status',
            '─────────────',
            'Pest   passed',
            'Git    failed',
        ]);
    });

    it('wraps cells without truncating them', function (int $width): void {
        [$headers, $rows] = tuiTable();
        $lines = WrappedTable::render(Profile::pretty($width, color: false), $headers, $rows);

        expectLinesFit($lines, $width);
        expectWordsIntact($lines, [$rows[0][1], $rows[1][1], 'Tarpit', 'review']);
        expect(tuiPlain($lines))->toContain('nickname changes.');
    })->with(TUI_WIDTHS);

    it('separates rows with a blank line only when a row wraps', function (): void {
        [$headers, $rows] = tuiTable();

        expect(WrappedTable::render(Profile::pretty(78, color: false), $headers, $rows))->toContain('')
            ->and(WrappedTable::render(Profile::pretty(96, color: false), ['A', 'B'], [['x', 'y'], ['z', 'w']]))->not->toContain('');
    });

    it('stacks each row when the longest words cannot sit side by side', function (): void {
        $headers = ['Approved model', 'Status', 'Reasons'];
        $rows = [['gpt-oss:120b-code', 'recommended_fit', 'recommended_memory_available_with_headroom']];
        $lines = WrappedTable::render(Profile::pretty(40, color: false), $headers, $rows);

        expect($lines[0])->toBe('gpt-oss:120b-code')
            ->and(tuiPlain($lines))->toContain('Status')->toContain('recommended_fit')
            ->and(tuiPlain($lines))->toContain('recommended_memory_available_with_headroom');
    });

    it('drops the header from a stacked two column row', function (): void {
        $lines = WrappedTable::render(Profile::pretty(40, color: false), ['Name', 'Value'], [['a_very_long_identifier_name', 'another_very_long_value_here']]);

        expect($lines)->toBe(['a_very_long_identifier_name', '  another_very_long_value_here']);
    });

    it('draws nothing without headers', function (): void {
        expect(WrappedTable::render(Profile::pretty(), [], []))->toBe([]);
    });
});

describe('Callout, Steps and Summary', function (): void {
    it('sets a callout off with a bar and wraps its message', function (int $width): void {
        $lines = Callout::render(Profile::pretty($width, color: false), Status::Warn, TUI_SENTENCE, 'Note');

        expect($lines[0])->toBe('│ Note')->and($lines[1])->toStartWith('│ Molly');
        foreach ($lines as $line) {
            expect($line)->toStartWith('│');
        }
        expectLinesFit($lines, $width);
        expectWordsIntact($lines, [TUI_SENTENCE]);
    })->with(TUI_WIDTHS);

    it('numbers steps and marks done, next and ahead without a percentage', function (): void {
        $lines = Steps::render(Profile::pretty(78, color: false), [
            new Step('Saved the task', Status::Pass),
            new Step('Check the workspace', Status::Info, ['php artisan molly:doctor']),
            new Step('Start the demo', Status::Skip, ['php artisan molly:start demo-greeting']),
        ]);

        expect($lines)->toBe([
            '✓ 1. Saved the task',
            '▸ 2. Check the workspace',
            '     php artisan molly:doctor',
            '○ 3. Start the demo',
            '     php artisan molly:start demo-greeting',
        ])->and(tuiPlain($lines))->not->toContain('%');
    });

    it('wraps long step commands between words', function (): void {
        $command = 'php artisan molly:bloom-contract demo-greeting --workspace-id=… --branch=… --base-sha=…';
        $lines = Steps::render(Profile::pretty(40, color: false), [new Step('Open Bloom', Status::Skip, [$command])]);

        expectLinesFit($lines, 40);
        expectWordsIntact($lines, [$command]);
    });

    it('ends a command with a summary line and details', function (): void {
        $lines = Summary::render(Profile::pretty(78, color: false), Status::Pass, 'Molly is ready.', ['6 passed, 0 not verified, 0 failed.']);

        expect($lines)->toBe(['✓ Molly is ready.', '  6 passed, 0 not verified, 0 failed.'])
            ->and(Summary::render(Profile::pretty(78, color: false), Status::Fail, 'Resolve the failed checks.')[0])->toBe('✗ Resolve the failed checks.');
    });
});

describe('PathScrubber', function (): void {
    it('replaces local paths and keeps everything else', function (string $input, string $expected): void {
        expect(PathScrubber::scrub($input))->toBe($expected);
    })->with([
        'home directory' => ['models live in /Users/example/.ollama/models now', 'models live in <path> now'],
        'tilde' => ['default ~/.ollama/models', 'default <path>'],
        'binary in quotes' => ["'/opt/homebrew/bin/ollama' --version", "'<path>' --version"],
        'device' => ['df -kP on /dev/disk3s5 failed', 'df -kP on <path> failed'],
        'in parentheses' => ['PHP is_writable(/Users/example/m)', 'PHP is_writable(<path>)'],
        'relative' => ['see ./storage/models', 'see <path>'],
        'url' => ['GET http://localhost:11434/api/tags', 'GET http://localhost:11434/api/tags'],
        'words with a slash' => ['and/or 10 GB/s n/a', 'and/or 10 GB/s n/a'],
        'plain text' => ['recommended_memory_available', 'recommended_memory_available'],
    ]);
});

describe('Profile', function (): void {
    it('is plain for output that is not a color terminal', function (): void {
        // Tests never run on a TTY, so even a decorated buffer stays plain.
        $decorated = new BufferedOutput(decorated: true);

        expect(Profile::detect(new BufferedOutput)->pretty)->toBeFalse()
            ->and(Profile::detect($decorated)->pretty)->toBeFalse()
            ->and(Profile::detect($decorated, json: true)->pretty)->toBeFalse()
            ->and(Profile::plain()->pretty)->toBeFalse();
    });

    it('keeps the content width between 38 and 96 columns', function (): void {
        expect(Profile::pretty(10)->width)->toBe(Profile::MIN_WIDTH)->and(Profile::MIN_WIDTH)->toBeGreaterThanOrEqual(Wordmark::width())
            ->and(Profile::pretty(500)->width)->toBe(Profile::MAX_WIDTH)
            ->and(Profile::pretty(78)->width)->toBe(78);
    });
});

describe('Tui', function (): void {
    it('writes each block with a margin and a blank line before it', function (): void {
        $output = new BufferedOutput;
        $tui = new Tui(Profile::pretty(78, color: false), $output);
        $tui->header('doctor');
        $tui->divider('Checks');
        $tui->rows([new StatusRow(Status::Pass, 'Pest', 'Pest is installed.')]);
        $tui->summary(Status::Pass, 'Molly is ready.');

        expect($output->fetch())->toBe(implode("\n", [
            ' MOLLY / doctor',
            '',
            ' ── Checks '.str_repeat('─', 78 - 6 - 4),
            ' ✓ Pest  Pest is installed.',
            '',
            ' ✓ Molly is ready.',
            '',
        ]));
    });

    it('writes nothing for an empty block', function (): void {
        $output = new BufferedOutput;
        $tui = new Tui(Profile::pretty(), $output);
        $tui->rows([]);
        $tui->table([], []);

        expect($output->fetch())->toBe('');
    });
});
