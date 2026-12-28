<?php

namespace Sifrious\Molly\Http;

use Illuminate\Contracts\View\View;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;
use Illuminate\Validation\ValidationException;
use RuntimeException;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\ImportGitHubIssue;
use Sifrious\Molly\Actions\InspectTask;
use Sifrious\Molly\Actions\ListTasks;
use Sifrious\Molly\Actions\NameTask;
use Sifrious\Molly\Actions\QueueTask;
use Sifrious\Molly\Actions\ReadWriters;
use Sifrious\Molly\Actions\RequestTaskCommand;
use Sifrious\Molly\Actions\StopTask;
use Sifrious\Molly\Contracts\TaskStatus;
use Sifrious\Molly\Models\Task;

class TaskController
{
    public function index(Request $request, ListTasks $tasks, ReadWriters $writers): View
    {
        $status = TaskStatus::tryFrom((string) $request->query('status'));
        $shown = $tasks->handle(100, $status)->load('runs');

        return view('molly::tasks', [
            'tasks' => $shown,
            'writers' => $shown->mapWithKeys(fn (Task $task): array => [$task->id => $writers->ofTask($task, $task->runs->last())])->all(),
            'counts' => Task::query()->toBase()->selectRaw('status, count(*) as total')->groupBy('status')->pluck('total', 'status')->all(),
            'status' => $status,
        ]);
    }

    public function create(): View
    {
        return view('molly::create');
    }

    public function store(Request $request, CreateTask $create, ImportGitHubIssue $import): RedirectResponse
    {
        $data = $request->validate([
            'prompt' => ['nullable', 'required_without:issue_url', 'string', 'max:8192'],
            'issue_url' => ['nullable', 'string', 'max:2048'],
            'nickname' => ['nullable', 'string'],
            'ticket' => ['nullable', 'string', 'max:32'],
            'workspace' => ['required', 'string', 'max:4096'],
            'paths' => ['nullable', 'string', 'max:32768'],
            'test_path' => ['required', 'string', 'max:4096'],
            'allow_test_edits' => ['sometimes', 'boolean'],
        ]);
        $paths = array_values(array_filter(array_map('trim', preg_split('/\r\n|\r|\n/', $data['paths'] ?? ''))));
        $allowTestEdits = $request->boolean('allow_test_edits');
        try {
            $task = ! empty($data['issue_url'])
                ? $import->handle($data['issue_url'], $data['workspace'], $paths, $data['test_path'], nickname: $data['nickname'] ?? null, allowTestEdits: $allowTestEdits, ticket: $data['ticket'] ?? null)
                : $create->handle($data['prompt'], $data['workspace'], $paths, $data['test_path'], nickname: $data['nickname'] ?? null, allowTestEdits: $allowTestEdits, ticket: $data['ticket'] ?? null);
        } catch (RuntimeException $exception) {
            throw ValidationException::withMessages(['task' => $exception->getMessage()]);
        }

        return redirect()->route('molly.tasks.show', $task->id)->with('status', 'Task saved. No run has started.');
    }

    public function show(string $task, InspectTask $inspect): View
    {
        $record = Task::findByReference($task);
        abort_if($record === null, 404);

        return view('molly::task', $inspect->handle($record));
    }

    public function start(string $task, Request $request, QueueTask $queue, RequestTaskCommand $command): RedirectResponse|JsonResponse
    {
        return $request->expectsJson() ? $this->command($task, 'start', $request, $command) : $this->dispatch($task, $queue, false);
    }

    public function name(Request $request, string $task, NameTask $name): RedirectResponse
    {
        $record = Task::findByReference($task);
        abort_if($record === null, 404);
        $data = $request->validate(['nickname' => ['required', 'string']]);

        try {
            $name->handle($record->id, $data['nickname']);
        } catch (RuntimeException $exception) {
            throw ValidationException::withMessages(['nickname' => $exception->getMessage()]);
        }

        return redirect()->route('molly.tasks.show', $record->id)->with('status', 'Nickname saved. Use the nickname in Molly task commands.');
    }

    public function retry(string $task, Request $request, QueueTask $queue, RequestTaskCommand $command): RedirectResponse|JsonResponse
    {
        return $request->expectsJson() ? $this->command($task, 'retry', $request, $command) : $this->dispatch($task, $queue, true);
    }

    /**
     * The answer the Factory reads: whether Molly took the command, as RequestTaskCommand decides.
     * The page sends the status it showed, so a command from an out-of-date page is refused.
     */
    private function command(string $task, string $name, Request $request, RequestTaskCommand $command): JsonResponse
    {
        $record = Task::findByReference($task);
        abort_if($record === null, 404);
        $data = $request->validate(['expected_status' => ['nullable', 'string', Rule::in(array_column(TaskStatus::cases(), 'value'))]]);

        return response()->json($command->handle($record, $name, $data['expected_status'] ?? null))->header('Cache-Control', 'no-store');
    }

    private function dispatch(string $task, QueueTask $queue, bool $retry): RedirectResponse
    {
        $record = Task::findByReference($task);
        abort_if($record === null, 404);
        try {
            $queue->handle($record->id, $retry);
        } catch (RuntimeException $exception) {
            throw ValidationException::withMessages(['queue' => $exception->getMessage()]);
        }

        return redirect()->route('molly.tasks.show', $record->id)->with('status', 'Execution requested. The queue worker checks task state and attempt limits before starting. Refresh this page to read the result.');
    }

    public function stop(string $task, Request $request, StopTask $stop, RequestTaskCommand $command): RedirectResponse|JsonResponse
    {
        if ($request->expectsJson()) {
            return $this->command($task, 'stop', $request, $command);
        }
        try {
            $record = $stop->handle($task);
        } catch (RuntimeException $exception) {
            throw ValidationException::withMessages(['task' => $exception->getMessage()]);
        }

        return redirect()->route('molly.tasks.show', $record->id)->with('status', 'Stop requested. An active model request or test process may finish before execution stops.');
    }
}
