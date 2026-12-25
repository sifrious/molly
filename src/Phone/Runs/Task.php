<?php

namespace Sifrious\Molly\Phone\Runs;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Code;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Task
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.task';

    private const array ACTIONS = [
        'start' => ['Start task', ['pending']],
        'retry' => ['Retry task', ['failed', 'stopped']],
        'stop' => ['Stop task', ['pending', 'running']],
    ];

    public Stack $content;

    /**
     * @param  list<string>  $paths
     * @param  list<array{id: string, status: string}>  $runs
     * @param  array{url: string, merge_sha?: string|null}|null  $linkedPr
     */
    public function __construct(
        string $id,
        string $status,
        string $displayStatus,
        string $workspace,
        string $testPath,
        string $prompt,
        array $paths,
        array $runs = [],
        ?string $nickname = null,
        ?string $typedNickname = null,
        ?string $stopRequestedAt = null,
        ?string $issueUrl = null,
        ?array $linkedPr = null,
        ?string $journal = null,
    ) {
        $url = '/molly/tasks/'.$id;

        $this->content = new Stack([
            new Heading($nickname ?? 'Task'),
            new Line('Find linked Amp threads', 'LINK', Press::open($url.'/connections')),
            new Line('Check workspace readiness', 'LINK', Press::open('/molly/readiness?workspace='.rawurlencode($workspace))),
            new Facts(['Task ID' => $id, 'Status' => $status, 'Display status' => $displayStatus, 'Workspace' => $workspace, 'Required test' => $testPath]),
            new Field('Nickname', Press::set('nickname'), $typedNickname ?? $nickname, 'Choose a unique name such as hello-endpoint to use in task commands. Use letters, digits, or hyphens, starting with a letter. Molly stores nicknames in lowercase.'),
            new Button('Save nickname', Press::call('name', $id)),
            $stopRequestedAt === null ? null : 'Stop requested at '.$stopRequestedAt.'.',
            new Line('Prompt', 'HEADING'),
            new Code($prompt),
            new Line('Selected files', 'HEADING'),
            new Bullets(array_map(fn (string $path) => new Line($path, 'MONO'), $paths)),
            self::source($issueUrl, $linkedPr),
            new Line('Project journal', 'HEADING'),
            $journal === null ? null : ['The records as they were when molly:journal --project last ran:', new Line($journal, 'MONO')],
            'Write the project journal from the saved task records:',
            new Code('php artisan molly:journal '.($nickname ?? $id).' --project'),
            new Wrap(array_map(
                fn (string $action) => new Button(self::ACTIONS[$action][0], Press::call($action, $id)),
                array_keys(array_filter(self::ACTIONS, fn (array $action) => in_array($status, $action[1], true))),
            )),
            new Line('Refresh task', 'LINK', Press::open($url)),
            'The queue worker starts each attempt. Refresh this page to see the result.',
            new Fold('If no attempt appears', 'Check the queue worker output and failed jobs. The worker checks the task state and attempt limit before starting a run.'),
            new Button('Get next-step advice', Press::call('advice', $id)),
            'Reading this page is side-effect free. Requesting advice checks attempt limits and saved evidence. Optional Jev classification through Laravel AI may recommend a next step when enabled; it stays advisory and cannot override Pest, Tarpit, retries, or completion.',
            new Line('Attempts', 'HEADING'),
            $runs === [] ? 'No attempts recorded.' : new Rows(array_map(
                fn (array $run) => new Row(new Line($run['id'], 'LINK'), ['Status' => $run['status']], Press::open('/molly/runs/'.$run['id'])),
                $runs,
            ), 'Run history, oldest first'),
        ]);
    }

    private static function source(?string $issueUrl, ?array $linkedPr): array
    {
        if ($issueUrl === null && $linkedPr === null) {
            return [];
        }

        return [
            new Line('Source context', 'HEADING'),
            'Imported issue text is task context, not verification evidence. Molly does not open or merge a pull request.',
            new Facts([
                ...($issueUrl === null ? [] : ['GitHub issue' => new Line($issueUrl, 'LINK', Press::open($issueUrl))]),
                ...($linkedPr === null ? [] : ['Recorded pull request' => new Line($linkedPr['url'], 'LINK', Press::open($linkedPr['url']))]),
                ...(isset($linkedPr['merge_sha']) ? ['Recorded merge SHA' => new Line($linkedPr['merge_sha'], 'MONO')] : []),
            ]),
        ];
    }
}
