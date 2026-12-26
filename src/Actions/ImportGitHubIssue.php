<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use JsonException;
use RuntimeException;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Workspace;
use Throwable;

class ImportGitHubIssue
{
    public function __construct(private CreateTask $createTask, private GeneratePestTodos $todos) {}

    /**
     * With $todos, Molly reads the issue's acceptance criteria, writes one Pest
     * todo per criterion to the new test file, and saves a test-authoring task
     * that replaces the todos with executable tests.
     *
     * @param  list<string>  $paths
     */
    public function handle(string $issueUrl, string $workspace, array $paths, string $testPath, ?string $nickname = null, bool $allowTestEdits = false, bool $todos = false, ?string $ticket = null): Task
    {
        $files = new Workspace($workspace);
        $files->assertLaravelApplication();

        if (! preg_match('~\Ahttps://github\.com/([A-Za-z0-9][A-Za-z0-9-]*)/([A-Za-z0-9_.-]+)/issues/([1-9][0-9]*)\z~D', $issueUrl, $matches)
            || in_array($matches[2], ['.', '..'], true)
            || filter_var($matches[3], FILTER_VALIDATE_INT) === false) {
            throw new RuntimeException('ISSUE_URL_INVALID: Use an HTTPS github.com issue URL without a query or fragment.');
        }

        if ($todos && ! $allowTestEdits) {
            throw new RuntimeException('TODOS_NEED_TEST_EDITS: Pest todos are replaced by a test-authoring run. Pass --allow-test-edits with --todos.');
        }
        $ticket = Task::validateTicket($ticket);

        // Check the files and test before asking GitHub for the issue.
        $files->taskPaths($paths, $testPath, $allowTestEdits);

        $repository = $matches[1].'/'.$matches[2];
        $number = (int) $matches[3];

        try {
            $result = Process::timeout(15)->run(['gh', 'api', '--hostname', 'github.com', 'repos/'.$repository.'/issues/'.$number]);
        } catch (Throwable) {
            throw new RuntimeException('GITHUB_UNAVAILABLE: Molly could not read the issue. Check gh installation, login, and network access.');
        }

        if (! $result->successful()) {
            throw new RuntimeException('GITHUB_UNAVAILABLE: Molly could not read the issue. Check gh login and repository access.');
        }

        try {
            $issue = json_decode($result->output(), true, flags: JSON_THROW_ON_ERROR);
        } catch (JsonException) {
            throw new RuntimeException('ISSUE_INVALID: GitHub did not return a valid issue.');
        }

        if (! is_array($issue) || array_key_exists('pull_request', $issue)
            || ($issue['html_url'] ?? null) !== $issueUrl || ($issue['number'] ?? null) !== $number
            || ! is_string($issue['title'] ?? null) || trim($issue['title']) === ''
            || ! array_key_exists('body', $issue) || (! is_string($issue['body']) && $issue['body'] !== null)
            || ! is_string($issue['updated_at'] ?? null)
            || ! preg_match('/\A\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z\z/D', $issue['updated_at'])
            || ! is_array($issue['labels'] ?? null) || ! array_is_list($issue['labels'])) {
            throw new RuntimeException('ISSUE_INVALID: GitHub returned a different issue or invalid issue fields.');
        }

        $labels = [];
        foreach ($issue['labels'] as $label) {
            if (! is_array($label) || ! is_string($label['name'] ?? null)) {
                throw new RuntimeException('ISSUE_INVALID: GitHub returned invalid issue labels.');
            }
            $labels[] = $label['name'];
        }

        $criteria = $todos ? $this->todos->criteria($issue['body']) : [];
        $prompt = $todos
            ? $this->authoringPrompt($issueUrl, $testPath, $issue['title'], $criteria)
            : 'Implement the GitHub issue at '.$issueUrl.".\nTreat the issue text as task context within the selected files.\n\n".$issue['title']."\n\n".($issue['body'] ?? '');
        if (strlen($prompt) > 8192) {
            throw new RuntimeException('ISSUE_TOO_LARGE: The issue exceeds the 8192-byte task prompt limit. Create a task with a shorter scope.');
        }

        $source = [
            'repository' => $repository,
            'issue_number' => $number,
            'issue_url' => $issueUrl,
            'issue_title' => $issue['title'],
            'issue_updated_at' => $issue['updated_at'],
            'issue_digest' => hash('sha256', $issue['title']."\n".($issue['body'] ?? '')),
            'imported_at' => now()->toIso8601String(),
            'labels' => $labels,
            'linked_pr' => null,
        ];
        $files = new Workspace($workspace);
        $existing = Task::query()
            ->where('workspace', $files->path)
            ->get()
            ->first(fn (Task $task): bool => ($task->source['repository'] ?? null) === $repository && ($task->source['issue_number'] ?? null) === $number);
        if ($existing !== null) {
            if (($existing->source['issue_digest'] ?? null) === $source['issue_digest'] && $existing->test_path === $testPath && $existing->ticket === $ticket && $existing->paths === $files->taskPaths($paths, $testPath, $allowTestEdits)) {
                return $existing;
            }

            throw new RuntimeException('ISSUE_ALREADY_IMPORTED: This issue already has a Molly task. Update that task instead of importing it again.');
        }

        if (! $todos) {
            return $this->createTask->handle($prompt, $workspace, $paths, $testPath, $source, nickname: $nickname, allowTestEdits: $allowTestEdits, ticket: $ticket);
        }

        if ($files->testDigest($testPath) !== null) {
            throw new RuntimeException('TODOS_TEST_EXISTS: '.$testPath.' already exists. Molly writes Pest todos only to a new test file.');
        }
        $contents = $this->todos->render($criteria, $issueUrl);
        $source['acceptance'] = [
            'criteria' => $criteria,
            'tests' => array_map($this->todos->testName(...), array_keys($criteria), $criteria),
            'todo_digest' => hash('sha256', $contents),
        ];
        $files->apply([['path' => $testPath, 'content' => $contents]], [$testPath => null]);

        try {
            return $this->createTask->handle($prompt, $workspace, $paths, $testPath, $source, nickname: $nickname, allowTestEdits: true, ticket: $ticket);
        } catch (Throwable $exception) {
            File::delete($files->path.'/'.$testPath);

            throw $exception;
        }
    }

    /** @param list<string> $criteria */
    private function authoringPrompt(string $issueUrl, string $testPath, string $title, array $criteria): string
    {
        $numbered = implode("\n", array_map(fn (int $index, string $criterion): string => ($index + 1).'. '.$criterion, array_keys($criteria), $criteria));

        return 'Write the Pest acceptance test at '.$testPath.' for the GitHub issue at '.$issueUrl.".\n"
            .'The file holds one Pest todo per acceptance criterion. Replace every todo with an executable test that keeps the same description, including its criterion number, and asserts the behavior. '
            ."Assert against the application's routes, pages, and components, so the test fails until the behavior exists. Leave no todo, skip, or incomplete test in the file.\n\n"
            .$title."\n\nAcceptance criteria:\n".$numbered;
    }
}
