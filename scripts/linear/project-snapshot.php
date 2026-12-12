<?php

declare(strict_types=1);

/*
 * Writes the local Linear project snapshot that /molly/tickets/upcoming reads.
 *
 * Usage:
 *   LINEAR_API_KEY=... php scripts/linear/project-snapshot.php --fetch <project-uuid> [--out <file>]
 *   php scripts/linear/project-snapshot.php --import <file>... [--date <iso>] [--out <file>]
 *
 * --fetch reads every issue in the project and its blockers. It only reads.
 * --import reads JSON saved from the Linear MCP server, in two shapes:
 *   {"issues": [...]}  a list_issues page. Its issues belong to the project.
 *   [...]              get_issue results. They add blocking relations to project issues. A result
 *                      for an issue outside the project records its status, so a blocker can be named.
 *
 * Titles are kept as Linear has them, private names included, so the file goes to
 * MOLLY_HOME/linear/project.json (mode 0600) and never into this repository.
 */

function fail(string $message, int $code = 2): never
{
    fwrite(STDERR, $message."\n");
    exit($code);
}

/** @return array<mixed> */
function readExport(string $file): array
{
    $data = is_file($file) ? json_decode((string) file_get_contents($file), true) : null;
    if (! is_array($data)) {
        fail("{$file} is not a readable JSON file.");
    }

    return $data;
}

/**
 * @param  list<array<string, mixed>>  $members  list_issues results
 * @param  list<array<string, mixed>>  $details  get_issue results
 * @return array<string, mixed>
 */
function snapshot(array $members, array $details, string $fetchedAt): array
{
    $issues = [];
    foreach ($members as $issue) {
        $key = (string) $issue['id'];
        $issues[$key] = [
            'key' => $key,
            'title' => (string) $issue['title'],
            'url' => (string) $issue['url'],
            'status' => (string) $issue['status'],
            'type' => (string) $issue['statusType'],
            'priority' => (int) ($issue['priority']['value'] ?? 0),
            'assignee' => $issue['assignee'] ?? null,
            'parent' => $issue['parentId'] ?? null,
            'blockedBy' => [],
            'blockersRead' => false,
        ];
    }

    $outside = [];
    foreach ($details as $detail) {
        $key = (string) $detail['id'];
        if (! isset($issues[$key])) {
            if (isset($detail['title'], $detail['status'], $detail['statusType'])) {
                $outside[$key] = ['title' => $detail['title'], 'status' => $detail['status'], 'type' => $detail['statusType']];
            }

            continue;
        }
        if (! isset($detail['relations'])) {
            continue;
        }
        $issues[$key]['blockersRead'] = true;
        foreach ($detail['relations']['blockedBy'] ?? [] as $other) {
            $issues[$key]['blockedBy'][] = (string) $other['id'];
        }
        foreach ($detail['relations']['blocks'] ?? [] as $other) {
            if (isset($issues[$other['id']])) {
                $issues[$other['id']]['blockedBy'][] = $key;
            }
        }
    }

    foreach ($issues as &$issue) {
        $issue['blockedBy'] = array_values(array_unique($issue['blockedBy']));
        sort($issue['blockedBy'], SORT_NATURAL);
    }
    unset($issue);
    uksort($issues, 'strnatcmp');
    uksort($outside, 'strnatcmp');

    return ['fetched_at' => $fetchedAt, 'source' => 'Linear', 'issues' => $issues, 'outside' => $outside];
}

/** @return array{list<array<string, mixed>>, list<array<string, mixed>>} */
function fetchProject(string $project): array
{
    $token = getenv('LINEAR_API_KEY');
    if (! is_string($token) || $token === '') {
        fail('Set LINEAR_API_KEY to a personal Linear API key, or use --import.');
    }
    $query = <<<'GQL'
        query Project($id: String!, $after: String) {
          project(id: $id) {
            issues(first: 25, after: $after) {
              pageInfo { hasNextPage endCursor }
              nodes {
                identifier title url priority
                state { name type }
                assignee { name }
                parent { identifier }
                inverseRelations(first: 50) {
                  pageInfo { hasNextPage }
                  nodes { type issue { identifier title state { name type } } }
                }
              }
            }
          }
        }
        GQL;

    $members = [];
    $details = [];
    $after = null;
    do {
        $raw = @file_get_contents(getenv('LINEAR_API_URL') ?: 'https://api.linear.app/graphql', false, stream_context_create(['http' => [
            'method' => 'POST',
            'header' => "Content-Type: application/json\r\nAuthorization: {$token}\r\n",
            'content' => json_encode(['query' => $query, 'variables' => ['id' => $project, 'after' => $after]], JSON_THROW_ON_ERROR),
            'ignore_errors' => true,
            'timeout' => 30,
        ]]));
        $reply = is_string($raw) ? json_decode($raw, true) : null;
        $page = $reply['data']['project']['issues'] ?? null;
        if (! is_array($page)) {
            fail('Linear did not return the project: '.($reply['errors'][0]['message'] ?? 'no response').'. Nothing was written.', 1);
        }
        foreach ($page['nodes'] as $node) {
            $members[] = [
                'id' => $node['identifier'],
                'title' => $node['title'],
                'url' => $node['url'],
                'status' => $node['state']['name'],
                'statusType' => $node['state']['type'],
                'priority' => ['value' => $node['priority']],
                'assignee' => $node['assignee']['name'] ?? null,
                'parentId' => $node['parent']['identifier'] ?? null,
            ];
            if ($node['inverseRelations']['pageInfo']['hasNextPage']) {
                fail("{$node['identifier']} has more than 50 incoming relations, so its blockers would be incomplete. Nothing was written.", 1);
            }
            $blockers = [];
            foreach ($node['inverseRelations']['nodes'] as $relation) {
                if ($relation['type'] === 'blocks') {
                    $blocker = $relation['issue'];
                    $blockers[] = ['id' => $blocker['identifier']];
                    $details[] = ['id' => $blocker['identifier'], 'title' => $blocker['title'], 'status' => $blocker['state']['name'], 'statusType' => $blocker['state']['type']];
                }
            }
            $details[] = ['id' => $node['identifier'], 'relations' => ['blockedBy' => $blockers]];
        }
        $after = $page['pageInfo']['endCursor'];
    } while ($page['pageInfo']['hasNextPage']);

    return [$members, $details];
}

$options = ['--date' => date('c'), '--out' => rtrim(getenv('MOLLY_HOME') ?: (getenv('HOME') ?: sys_get_temp_dir()).'/.molly', '/').'/linear/project.json'];
$values = [];
$args = array_slice($argv, 1);
$mode = array_shift($args);
while (($arg = array_shift($args)) !== null) {
    if (array_key_exists($arg, $options)) {
        $options[$arg] = array_shift($args) ?? fail("{$arg} needs a value.");
    } else {
        $values[] = $arg;
    }
}

if ($mode === '--fetch' && count($values) === 1) {
    [$members, $details] = fetchProject($values[0]);
} elseif ($mode === '--import' && $values !== []) {
    $members = [];
    $details = [];
    foreach ($values as $file) {
        $data = readExport($file);
        if (isset($data['issues'])) {
            $members = [...$members, ...$data['issues']];
        } else {
            $details = [...$details, ...array_values($data)];
        }
    }
} else {
    fail("Usage: --fetch <project-uuid> [--out <file>]\n       --import <file>... [--date <iso>] [--out <file>]");
}

if ($members === []) {
    fail('No project issues were found. Nothing was written.');
}

$snapshot = snapshot($members, $details, $options['--date']);
$directory = dirname($options['--out']);
if (! is_dir($directory) && ! mkdir($directory, 0700, true)) {
    fail("Could not create {$directory}.", 1);
}
$staged = $options['--out'].'.'.getmypid().'.tmp';
file_put_contents($staged, json_encode($snapshot, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");
chmod($staged, 0600);
rename($staged, $options['--out']);

$read = count(array_filter($snapshot['issues'], static fn (array $issue): bool => $issue['blockersRead']));
echo 'Wrote '.count($snapshot['issues'])." tickets to {$options['--out']}. Blockers were read for {$read}.\n";
