<?php

namespace Sifrious\Molly\Actions;

use RuntimeException;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\CodedMessage;
use Sifrious\Molly\Models\Task;

/**
 * A start, retry or stop a person asked for on the Factory. The command goes to the action that
 * owns it: QueueTask for a start or a retry, after LocalAgentBus says a worker could claim the
 * task, and StopTask for a stop. The answer says whether Molly took the command. It is never the
 * outcome of a run: the worker records that, and the board shows it when it does.
 *
 * A command for a task whose status is not the one the person saw is refused, so a command sent
 * from a page that a terminal command made out of date does nothing.
 */
class RequestTaskCommand
{
    public function __construct(private QueueTask $queue, private StopTask $stop, private LocalAgentBus $bus) {}

    /**
     * @return array{command: string, outcome: string, code: string|null, message: string, task: array{id: string, status: string, attempt: int, stopRequested: bool}, at: int}
     */
    public function handle(Task $task, string $command, ?string $expectedStatus = null): array
    {
        $task->refresh();
        if ($expectedStatus !== null && $task->status !== $expectedStatus) {
            return $this->answer($task, $command, 'refused', 'TASK_STATUS_CHANGED', 'The task is '.$task->status.' now, not '.$expectedStatus.'. Something else changed it, such as a command in a terminal. Read the board again.');
        }

        try {
            if ($command === 'stop') {
                if (! in_array($task->status, ['pending', 'running'], true)) {
                    return $this->answer($task, $command, 'refused', 'TASK_NOT_STOPPABLE', 'Only a pending or running task can be stopped. This one is '.$task->status.'.');
                }
                [$was, $asked] = [$task->status, $task->stop_requested_at !== null];
                $stopped = $this->stop->handle($task->id);

                return $this->answer($stopped, $command, $asked ? 'already_requested' : 'accepted', null, match (true) {
                    $asked => 'A stop was requested before. Nothing new was recorded.',
                    $was === 'pending' => 'Stopped before it started. Retry it to run it.',
                    $stopped->status === 'running' => 'Stop requested. The worker stops the run at its next check. A model request or a test that is running may finish first.',
                    default => 'Stopped. The run that was going ended as interrupted.',
                });
            }

            $retry = $command === 'retry';
            $this->bus->refuseUnclaimable($task, $retry);
            ['queued' => $queued] = $this->queue->request($task->id, $retry);
        } catch (RuntimeException $exception) {
            [$code, $message] = CodedMessage::split($exception->getMessage());

            return $this->answer($task->refresh(), $command, 'refused', $code ?? 'COMMAND_REFUSED', $message);
        }

        return $this->answer($task->refresh(), $command, $queued ? 'accepted' : 'already_requested', null, $queued
            ? ucfirst($command).' requested. The queue worker checks the task and its attempts before it runs it. The card shows what the worker records.'
            : 'A '.$command.' of this task already waits in the queue. No second one was added.');
    }

    /** @return array{command: string, outcome: string, code: string|null, message: string, task: array{id: string, status: string, attempt: int, stopRequested: bool}, at: int} */
    private function answer(Task $task, string $command, string $outcome, ?string $code, string $message): array
    {
        return [
            'command' => $command,
            'outcome' => $outcome,
            'code' => $code,
            'message' => $message,
            'task' => ['id' => $task->id, 'status' => $task->status, 'attempt' => (int) $task->attempt_number, 'stopRequested' => $task->stop_requested_at !== null],
            'at' => (int) now()->getTimestampMs(),
        ];
    }
}
