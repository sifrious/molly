<?php

namespace Sifrious\Molly\Phone\Runs;

use Sifrious\Molly\Execution\Isolation;
use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Choice;
use Sifrious\Molly\Phone\Base\Code;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Run
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.run';

    private const array STEPS = ['whole-run' => 'Whole run', 'task' => '1. Task & Scope', 'context' => '2. Graph & Context', 'model' => '3. Agentic Loop', 'verify' => '4. Verification & Review'];

    private const array PROVIDERS = ['ollama' => 'Local Ollama', 'openai_compatible' => 'Other (OpenAI-compatible endpoint)'];

    private const array CHECKS = ['A' => 'Derived state', 'B' => 'I/O and domain decisions', 'C' => 'Transport policy', 'D' => 'Hidden ordering', 'E' => 'Unused abstractions', 'F' => 'Size, nesting, duplication', 'G' => 'Caches and dependencies'];

    public Stack $content;

    /**
     * @param  array<string, mixed>  $report  the saved report of the run
     * @param  array{name: string, kind: string}  $writer
     * @param  list<array{label: string, status: string, detail: string}>  $pipeline
     * @param  list<array{role: string, label: string, content: string}>  $conversation
     * @param  list<string>  $localModels
     * @param  array<string, string>|null  $asked  the answer to the last question
     * @param  array<string, string>  $question  the fields of the question being written
     */
    public function __construct(
        string $id,
        string $status,
        string $workspace,
        array $report,
        array $writer,
        ?string $taskId = null,
        array $pipeline = [],
        array $conversation = [],
        array $localModels = [],
        ?array $asked = null,
        array $question = [],
    ) {
        $this->content = new Stack([
            new Heading('Run evidence'),
            new RunStatus($status, $report['phase'] ?? null, $taskId !== null),
            new Line('Refresh all evidence', 'LINK', Press::open('/molly/runs/'.$id)),
            $taskId === null ? null : new Line('View task and attempts', 'LINK', Press::open('/molly/tasks/'.$taskId)),
            $report['summary'] ?? null,
            isset($report['error']) ? new Notice(self::text($report['error']), true) : null,
            self::totals($report),
            $pipeline === [] ? null : new Plate('Process pipeline', new Rows(array_map(self::stage(...), $pipeline))),
            new Plate('Step input & output conversation', $conversation === []
                ? new Line('No step prompt/response transcript recorded for this run yet.', 'MUTED')
                : array_map(self::turn(...), $conversation)),
            new Plate('Ask a model about this run or step', [self::answer($asked), self::form($id, $localModels, $question)]),
            self::tarpit($report['review'] ?? [], $writer),
            self::clever($report),
            self::pest($report['verification'] ?? []),
            self::changes($report),
            self::snapshots($report['snapshots'] ?? []),
            isset($report['advice']) ? [
                new Line('Saved next-step advice', 'HEADING'),
                $report['advice']['reason'] ?? 'Read the saved advice in the complete report.',
                'Requested at '.($report['advice']['recorded_at'] ?? 'an unknown time').'. Task commands check current state and limits again.',
            ] : null,
            new Line('Run details', 'HEADING'),
            new Fold('Run ID and workspace', new Facts(['Run ID' => $id, 'Workspace' => $workspace, ...self::target($report['execution_target'] ?? [])])),
            empty($report['branches']) ? null : new Fold('Execution branch details', [
                'Execution mode: '.($report['mode'] ?? 'Not recorded').". A branch result is separate from the run's completion decision.",
                new Rows(array_map(self::branch(...), $report['branches']), 'Recorded branch outcomes'),
            ]),
            new Fold('Full saved report as JSON', new Code(json_encode($report, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE))),
        ]);
    }

    private static function text(mixed $value): string
    {
        return is_string($value) ? $value : json_encode($value);
    }

    private static function totals(array $report): Stack
    {
        $findings = $report['review']['findings'] ?? [];
        $blocking = count(array_filter($findings, fn (array $finding) => ($finding['severity'] ?? null) === 'blocking'));

        return new Stack([
            'Tarpit: '.count($report['review']['checks'] ?? []).' of 7 checks recorded. '.count($findings).' '.(count($findings) === 1 ? 'finding' : 'findings').' recorded, '.$blocking.' blocking.',
            'Clever: before '.($report['complexity_before']['status'] ?? 'not run').'; after '.($report['complexity_after']['status'] ?? 'not run').'.',
            self::tests($report['verification'] ?? []),
        ], true);
    }

    private static function tests(array $verification): string
    {
        return Isolation::pest($verification).' Tests: '.($verification['tests'] ?? 'Not recorded').'. Assertions: '.($verification['assertions'] ?? 'Not recorded').'.';
    }

    private static function stage(array $stage): Row
    {
        return new Row([new Line($stage['label'], 'STRONG'), new Line($stage['detail'], 'MUTED'), new Wrap(new Chip(strtoupper($stage['status'])))]);
    }

    private static function turn(array $turn): Plate
    {
        $words = 'Toggle full '.($turn['role'] === 'input' ? 'prompt' : 'output').' ('.strlen($turn['content']).' chars)';
        $content = new Code($turn['content']);

        return new Plate($turn['label'], strlen($turn['content']) > 500 ? new Fold($words, $content, true) : $content, new Chip(strtoupper($turn['role'])));
    }

    private static function answer(?array $asked): ?Notice
    {
        return $asked === null ? null : new Notice([
            new Line('Q: '.$asked['question'], 'MUTED'),
            match ($asked['status'] ?? 'ok') {
                'unconfigured', 'not_allowed' => new Line('Not sent: the model was not called', 'STRONG'),
                'error' => new Line('Model request failed', 'STRONG'),
                default => new Line('Model answer', 'MUTED'),
            },
            $asked['answer'],
        ], title: "{$asked['provider']} · {$asked['model']} (step: {$asked['step']})");
    }

    private static function form(string $id, array $localModels, array $question): array
    {
        $provider = $question['provider'] ?? 'ollama';

        return [
            new Choice('Target step', array_values(self::STEPS), Press::set('step'), self::STEPS[$question['step'] ?? 'whole-run']),
            new Choice('Model provider', array_values(self::PROVIDERS), Press::set('provider'), self::PROVIDERS[$provider]),
            new Field('Model', Press::set('model'), $question['model'] ?? $localModels[0] ?? 'qwen3-vl:2b-instruct', $localModels === [] ? null : 'Local models: '.implode(', ', $localModels), placeholder: 'Model name'),
            $provider === 'openai_compatible' ? [
                new Field('External endpoint (OpenAI-compatible)', Press::set('endpoint'), $question['endpoint'] ?? null, keyboard: 'url', placeholder: 'http://127.0.0.1:11434/v1/chat/completions'),
                new Field('API key env var (optional)', Press::set('api_key_env'), $question['api_key_env'] ?? null, placeholder: 'OPENAI_API_KEY'),
            ] : null,
            new Field('Question about this run or step', Press::set('question'), $question['question'] ?? null, lines: 2, placeholder: 'e.g. Why did verification fail, or what changed in the patch?'),
            new Button('Ask model', Press::call('ask', $id)),
        ];
    }

    private static function tarpit(array $review, array $writer): array
    {
        return [
            new Line('Tarpit review', 'HEADING'),
            ($writer['kind'] === 'unknown' ? 'The run does not say which model reviewed the supplied files.' : $writer['name'].' reviewed the supplied files.').' A clean review does not prove whole-repository safety.',
            new Rows(array_map(fn (string $code, string $label) => new Row(new Line($code.'. '.$label, 'STRONG'), [
                'Status' => $review['checks'][$code]['status'] ?? 'Not run',
                'Evidence' => $review['checks'][$code]['evidence'] ?? 'No evidence recorded.',
            ]), array_keys(self::CHECKS), self::CHECKS), 'All seven complexity checks'),
            new Line('Findings', 'SUBHEADING'),
            new Rows(array_map(fn (array $finding) => new Row([
                new Line($finding['path'].':'.$finding['line'], 'STRONG'),
                $finding['severity'].' / '.$finding['classification'],
                $finding['problem'],
                'Suggested change: '.$finding['recommendation'],
            ]), $review['findings'] ?? []), empty: 'No findings recorded. Missing review evidence does not count as a clean review.'),
        ];
    }

    private static function clever(array $report): array
    {
        $before = array_column($report['complexity_before']['probes'] ?? [], null, 'key');
        $after = array_column($report['complexity_after']['probes'] ?? [], null, 'key');
        $keys = array_keys($before + $after);

        return [
            new Line('Clever measurements', 'HEADING'),
            'Read each measurement separately. Lower counts alone do not prove a simpler design. Skipped checks are not passing checks. The default owned paths omit tests and resources/views.',
            array_map(fn (string $label, array $side) => [
                isset($side['reason']) ? $label.': '.$side['reason'] : null,
                isset($side['detail']) ? $label.' detail: '.self::text($side['detail']) : null,
            ], ['Before changes', 'After changes'], [$report['complexity_before'] ?? [], $report['complexity_after'] ?? []]),
            $keys === [] ? 'No Clever measurements recorded.' : null,
            array_map(fn (string $key) => new Probe($key, $before[$key] ?? [], $after[$key] ?? []), $keys),
        ];
    }

    private static function pest(array $verification): array
    {
        return [
            new Line('Pest verification', 'HEADING'),
            self::tests($verification),
            'Pest runs only the selected test file. Review the assertions because Molly may edit that file.',
            isset($verification['output']) ? new Fold('Test output', new Code($verification['output'])) : null,
        ];
    }

    private static function changes(array $report): array
    {
        $files = $report['changes'] ?? [];
        $components = $report['components'] ?? [];

        return [
            new Line('Changed files', 'HEADING'),
            ($report['changes_unavailable'] ?? false) ? 'Changed files could not be read. Inspect the workspace before retrying.' : null,
            $files === [] ? 'No changed files recorded.' : array_map(fn (array $change) => new Fold($change['path'].' · '.($change['status'] ?? 'Status not recorded'), [
                new Facts([
                    'Before SHA-256' => new Line($change['before_hash'] ?? 'Not recorded or file absent', 'MONO'),
                    'After SHA-256' => new Line($change['after_hash'] ?? 'Not recorded or file absent', 'MONO'),
                ]),
                'File contents are not stored in this report. Compare the workspace diff with these recorded hashes.',
            ]), $files),
            new Line('Component changes', 'SUBHEADING'),
            match (true) {
                ($components['status'] ?? null) !== 'compared' => $components['reason'] ?? 'Component changes were not recorded.',
                empty($components['changes']) => 'No recognized component source files were present in either run snapshot.',
                default => new Rows(array_map(
                    fn (array $component) => new Row(new Line($component['id'], 'MONO'), ['Kind' => $component['kind'], 'Status' => $component['status']]),
                    $components['changes'],
                ), 'Selected component source changes'),
            },
            'Component IDs describe recognized Blade and Livewire source paths. A source change does not establish a visual change.',
        ];
    }

    private static function snapshots(array $snapshots): array
    {
        return [
            new Line('Source snapshots', 'SUBHEADING'),
            $snapshots === [] ? 'Component snapshots were not recorded for this run.' : [
                self::snapshot('Task creation', $snapshots['task_creation'] ?? [], 'No task-creation snapshot is available. The original task context is unknown.'),
                self::snapshot('Before execution', $snapshots['before'] ?? []),
                self::snapshot('After execution', $snapshots['after'] ?? []),
            ],
        ];
    }

    private static function snapshot(string $label, array $snapshot, string $missing = 'Snapshot evidence is unavailable.'): Fold
    {
        return new Fold($label.': '.($snapshot['status'] ?? 'Not recorded'), match (true) {
            $snapshot === [] => $missing,
            ($snapshot['status'] ?? null) !== 'captured' => $snapshot['reason'] ?? 'Snapshot evidence is unavailable.',
            default => [
                'Captured '.$snapshot['captured_at'].'. A null hash means the selected file was absent at capture.',
                new Rows(array_map(fn (array $file) => new Row(new Line($file['path'], 'MONO'), [
                    'SHA-256' => new Line($file['sha256'] ?? 'File absent', 'MONO'),
                    'Component ID' => new Line($file['component']['id'] ?? 'Not a recognized component path', 'MONO'),
                ]), $snapshot['files']), $label.' source metadata'),
                'Preview: '.$snapshot['preview']['status'].'. '.$snapshot['preview']['reason'],
            ],
        });
    }

    private static function target(array $target): array
    {
        if (($target['kind'] ?? null) !== 'orb') {
            return [];
        }
        $orb = $target['orb'] ?? [];

        return [
            'Execution target' => 'Orb '.($orb['name'] ?? 'unknown').' ('.($target['target_id'] ?? 'no ID').'), '.($orb['runtime'] ?? 'unknown runtime').' / '.($orb['model'] ?? 'chosen by Amp'),
            'Starting revision' => new Line($target['starting_revision'] ?? 'Not recorded', 'MONO'),
            'Worktree diff' => ($target['diff']['status'] ?? null) === 'captured' ? 'sha256 '.$target['diff']['sha256'].', '.$target['diff']['bytes'].' bytes' : ($target['diff']['reason'] ?? 'Not recorded'),
            'Result' => $target['result'] ?? 'Not recorded',
        ];
    }

    private static function branch(array $branch): Row
    {
        return new Row([new Line($branch['kind'] ?? 'Unknown', 'STRONG'), new Line($branch['branch_id'] ?? 'Not recorded', 'MONO')], [
            'Status' => $branch['status'] ?? 'Not recorded',
            'Execution' => [$branch['execution_target'] ?? 'Not recorded', trim(($branch['provider'] ?? '').' '.($branch['model'] ?? ''))],
            'Timing' => ['Started '.($branch['started_at'] ?? 'Not recorded'), 'Finished '.($branch['finished_at'] ?? 'Not recorded')],
            'Failure' => $branch['failure_classification'] ?? 'None recorded',
        ]);
    }
}
