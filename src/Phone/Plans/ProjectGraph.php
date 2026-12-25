<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Knowledge\ProjectBoard;
use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Choice;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Meter;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class ProjectGraph
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.project-graph';

    public const array TYPES = ['github_issue' => 'GitHub issue', 'acceptance_test' => 'Required test', 'file' => 'File', 'approval' => 'Approval', 'pull_request' => 'Pull request', 'commit' => 'Commit'];

    private const array GRAPHS = ['framework' => 'Framework Docs Graph', 'application' => 'Application Code Graph', 'work' => 'Work / Project Graph'];

    public array $body;

    /**
     * @param  list<array<string, mixed>>  $nodes
     * @param  list<array<string, mixed>>  $edges
     */
    public function __construct(
        string $workspace,
        array $nodes = [],
        array $edges = [],
        array $blockers = [],
        string $database = '',
        bool $truncated = false,
        string $query = '',
        string $type = '',
        ?array $matched = null,
        ?array $selected = null,
        array $outgoing = [],
        array $incoming = [],
        ?array $source = null,
        array $coverage = [],
        ?array $indexed = null,
        public ?string $ref = null,
    ) {
        $labels = array_column($nodes, 'label', 'id');
        $lanes = self::lanes($nodes, $edges);
        $counts = array_count_values(array_map(fn (array $node) => $node['type'] ?? 'other', $nodes));
        arsort($counts);
        $filtered = $query !== '' || $type !== '';
        $shown = $matched ?? $nodes;
        $loop = new Line('Customize agentic loop', 'LINK', Press::open('/molly/loop'));
        $open = fn (string $id) => Press::open('/molly/graph?'.http_build_query(['workspace' => $workspace, 'node' => $id, 'q' => $query, 'type' => $type]));
        $link = fn (array $edge, string $end) => ['relation' => $edge['relation'], 'label' => $labels[$edge[$end]] ?? $edge[$end], 'press' => $open($edge[$end])];
        $this->body = [
            new Heading(
                'How the work connects.',
                count($lanes).(count($lanes) === 1 ? ' task' : ' tasks').' · '.count($nodes).' records · '.count($blockers).(count($blockers) === 1 ? ' blocker' : ' blockers'),
                'Each lane is a saved task. From top to bottom: what it may change, its attempts, their checks, and what blocked it or came out. This page rebuilds the graph from saved records. It does not start an agent or open a pull request.',
            ),
            new Plate(body: [
                new Field('Workspace', Press::set('workspace'), $workspace, 'Molly indexes the saved tasks of this directory.'.($database === '' ? '' : " The graph file is {$database}.")),
                new Button('Rebuild graph', Press::call('show')),
            ]),
            ...($truncated ? [new Notice('The view reached its 40-node limit. Blockers and tasks come first, so checks and files may be missing. Inspect one task with php artisan molly:project:query.')] : []),
            new Plate('Task lanes', $lanes === [] ? [
                new Line('This workspace has no saved tasks, so there is nothing to draw yet. Each task you save gets a lane here.'),
                new Button('Create task', Press::open('/molly/tasks/create')),
                new Line("The loop's own runs are not saved tasks. They are on Status.", 'MUTED'),
                new Line('Status', 'LINK', Press::open('/molly/status')),
            ] : $lanes),
            new Plate('Verification blockers', new Rows(array_map(fn (array $blocker) => new Row(new Line($blocker['label'], 'STRONG'), [
                'Verifier' => $blocker['metadata']['verifier'] ?? 'Not recorded',
                'State' => $blocker['metadata']['state'] ?? 'Not recorded',
            ]), $blockers), empty: 'No required verifier failures are indexed for this workspace.'), new Line((string) count($blockers), 'MUTED')),
            new Plate('Graph retrieval & code representation explorer', [
                new Field('Search nodes / code files / symbols', Press::set('q'), $query, placeholder: 'e.g. RunController, file, blocker'),
                new Choice('Node type', ['All types', ...array_map(fn (string $name) => self::option($name, $counts), array_keys($counts))], Press::set('type'), isset($counts[$type]) ? self::option($type, $counts) : 'All types'),
                new Button('Filter graph', Press::call('filter')),
                ...($filtered ? [new Line('Clear', 'LINK', Press::open('/molly/graph?'.http_build_query(['workspace' => $workspace])))] : []),
                ...($indexed === null ? [] : [new Notice((empty($indexed['ok']) ? 'Not indexed' : 'Indexed').': '.($indexed['message'] ?? ''), empty($indexed['ok']))]),
                new GraphIndex($workspace),
                ...($coverage === [] ? [] : [new Facts(array_combine(self::GRAPHS, array_map(
                    fn (string $graph) => ($coverage[$graph]['nodes'] ?? 0).' nodes, '.($coverage[$graph]['edges'] ?? 0).' edges',
                    array_keys(self::GRAPHS),
                )))]),
                new Line('Showing '.count($shown).' of '.count($nodes).' indexed nodes · '.count($edges).' relationships. Click any node below to inspect its source code and relationships.', 'MUTED'),
                ...($selected === null ? [] : [new GraphRecord($selected, array_map(fn (array $edge) => $link($edge, 'to'), $outgoing), array_map(fn (array $edge) => $link($edge, 'from'), $incoming), $source)]),
                ...($filtered ? [new Rows(array_map(fn (array $node) => new Row(new Line($node['label'] ?? '', 'MONO'), [
                    'Type' => self::TYPES[$node['type'] ?? ''] ?? $node['type'] ?? 'other',
                    'ID' => new Line($node['id'] ?? '', 'SMALL'),
                ]), $shown), empty: 'No nodes match that filter.')] : []),
            ], $loop),
            new Plate('Graph & code representation breakdown', $counts === []
                ? new Line('No indexed nodes yet. Run a task or index a workspace to populate code, verification, and task nodes.', 'MUTED')
                : array_map(fn (string $name, int $count) => new Meter($count / max($counts), (self::TYPES[$name] ?? $name).": {$count}"), array_keys($counts), $counts), $loop),
            new Fold('Every record and relationship', [
                new Rows(array_map(fn (array $edge) => new Row(new Line($edge['relation'], 'STRONG'), [
                    'From' => $labels[$edge['from']] ?? $edge['from'],
                    'To' => $labels[$edge['to']] ?? $edge['to'],
                ]), $edges), 'Relationships', 'This snapshot has no relationships yet.'),
                new Rows(array_map(fn (array $node) => new Row(new Line($node['label'], 'LINK'), ['Type' => $node['type']], $open($node['id'])), $nodes), 'Records, blockers first'),
            ], $edges === []),
        ];
    }

    private static function option(string $type, array $counts): string
    {
        return (self::TYPES[$type] ?? $type)." ({$counts[$type]})";
    }

    /** @return list<TaskLane> */
    private static function lanes(array $nodes, array $edges): array
    {
        $board = ProjectBoard::draw($nodes, $edges);

        return array_map(function (array $lane) use ($board, $edges) {
            $columns = [];
            foreach ($board['cards'] as $card) {
                if ($card['y'] >= $lane['top'] && $card['y'] < $lane['top'] + $lane['height']) {
                    $columns[$card['column']][] = $card;
                }
            }
            ksort($columns);

            return new TaskLane($lane['task'], $lane['attempts'], array_combine(array_map(fn (int $column) => ProjectBoard::COLUMNS[$column], array_keys($columns)), $columns), $edges);
        }, $board['lanes']);
    }
}
