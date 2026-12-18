<?php

use Illuminate\Contracts\Process\ProcessResult;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;

beforeEach(function () {
    $this->root = sys_get_temp_dir().'/molly-project-snapshot-'.Str::uuid();
    File::ensureDirectoryExists($this->root);
});

afterEach(function () {
    File::deleteDirectory($this->root);
});

function projectSnapshot(array $arguments, array $environment = []): ProcessResult
{
    return Process::env(['MOLLY_HOME' => test()->root.'/home', 'LINEAR_API_KEY' => '', ...$environment])
        ->run([PHP_BINARY, dirname(__DIR__, 2).'/scripts/linear/project-snapshot.php', ...$arguments]);
}

function exportedIssue(string $key, string $type = 'backlog', ?string $parent = null): array
{
    return ['id' => $key, 'title' => 'Ticket '.$key, 'url' => 'https://linear.app/example/issue/'.$key, 'status' => ucfirst($type), 'statusType' => $type, 'priority' => ['value' => 2, 'name' => 'High'], 'assignee' => null, 'parentId' => $parent];
}

it('merges pages and relations into a private snapshot under MOLLY_HOME', function () {
    File::put($this->root.'/page-1.json', json_encode(['issues' => [exportedIssue('T-10'), exportedIssue('T-2', parent: 'T-10')]]));
    File::put($this->root.'/page-2.json', json_encode(['issues' => [exportedIssue('T-3')]]));
    File::put($this->root.'/relations.json', json_encode([
        ['id' => 'T-2', 'relations' => ['blockedBy' => [['id' => 'X-9']], 'blocks' => [['id' => 'T-3'], ['id' => 'X-1']]]],
        ['id' => 'X-9', 'title' => 'Outside', 'status' => 'Backlog', 'statusType' => 'backlog'],
    ]));

    $result = projectSnapshot(['--import', $this->root.'/page-1.json', $this->root.'/page-2.json', $this->root.'/relations.json', '--date', '2026-12-12']);
    $file = $this->root.'/home/linear/project.json';
    $snapshot = File::json($file);

    expect($result->exitCode())->toBe(0)
        ->and($result->output())->toContain('Wrote 3 tickets')->toContain('Blockers were read for 1.')
        ->and(array_keys($snapshot['issues']))->toBe(['T-2', 'T-3', 'T-10'])
        ->and($snapshot['fetched_at'])->toBe('2026-12-12')
        ->and($snapshot['issues']['T-2'])->toMatchArray(['parent' => 'T-10', 'priority' => 2, 'type' => 'backlog', 'blockedBy' => ['X-9'], 'blockersRead' => true])
        ->and($snapshot['issues']['T-3'])->toMatchArray(['blockedBy' => ['T-2'], 'blockersRead' => false])
        ->and($snapshot['outside'])->toBe(['X-9' => ['title' => 'Outside', 'status' => 'Backlog', 'type' => 'backlog']])
        ->and(substr(sprintf('%o', fileperms($file)), -4))->toBe('0600');
});

it('writes nothing without project issues or an API key', function (array $arguments, string $message) {
    File::put($this->root.'/empty.json', '[]');

    $result = projectSnapshot(array_map(fn (string $argument): string => str_replace('{root}', $this->root, $argument), $arguments));

    expect($result->exitCode())->toBe(2)
        ->and($result->errorOutput())->toContain($message)
        ->and(File::exists($this->root.'/home'))->toBeFalse();
})->with([
    'no project issues' => [['--import', '{root}/empty.json'], 'No project issues were found'],
    'unreadable file' => [['--import', '{root}/missing.json'], 'is not a readable JSON file'],
    'no API key' => [['--fetch', 'project-uuid'], 'Set LINEAR_API_KEY'],
    'no mode' => [[], 'Usage:'],
]);

it('follows every page when it fetches a project', function () {
    $node = fn (string $key, array $blockers = []): array => [
        'identifier' => $key, 'title' => 'Ticket '.$key, 'url' => 'https://linear.app/example/issue/'.$key, 'priority' => 1,
        'state' => ['name' => 'Todo', 'type' => 'unstarted'], 'assignee' => null, 'parent' => null,
        'inverseRelations' => ['pageInfo' => ['hasNextPage' => false], 'nodes' => $blockers],
    ];
    $page = fn (array $nodes, ?string $next): string => json_encode(['data' => ['project' => ['issues' => ['pageInfo' => ['hasNextPage' => $next !== null, 'endCursor' => $next], 'nodes' => $nodes]]]]);
    File::put($this->root.'/first.json', $page([$node('T-1')], 'second'));
    File::put($this->root.'/second.json', $page([$node('T-2', [
        ['type' => 'blocks', 'issue' => ['identifier' => 'X-9', 'title' => 'Outside', 'state' => ['name' => 'Done', 'type' => 'completed']]],
        ['type' => 'related', 'issue' => ['identifier' => 'X-5', 'title' => 'Related', 'state' => ['name' => 'Todo', 'type' => 'unstarted']]],
    ])], null));
    File::put($this->root.'/server.php', '<?php $after = json_decode(file_get_contents("php://input"), true)["variables"]["after"]; echo file_get_contents(__DIR__."/".($after ?? "first").".json");');
    $port = random_int(20000, 40000);
    $server = Process::start([PHP_BINARY, '-S', '127.0.0.1:'.$port, $this->root.'/server.php']);

    try {
        for ($attempt = 0; $attempt < 50 && ! @fsockopen('127.0.0.1', $port); $attempt++) {
            usleep(100_000);
        }
        $result = projectSnapshot(['--fetch', 'project-uuid'], ['LINEAR_API_KEY' => 'test-key', 'LINEAR_API_URL' => 'http://127.0.0.1:'.$port]);
    } finally {
        $server->stop(1);
    }
    $snapshot = File::json($this->root.'/home/linear/project.json');

    expect($result->errorOutput())->toBe('')
        ->and(array_keys($snapshot['issues']))->toBe(['T-1', 'T-2'])
        ->and($snapshot['issues']['T-2'])->toMatchArray(['blockedBy' => ['X-9'], 'blockersRead' => true, 'priority' => 1])
        ->and($snapshot['outside'])->toBe(['X-9' => ['title' => 'Outside', 'status' => 'Done', 'type' => 'completed']]);
});
