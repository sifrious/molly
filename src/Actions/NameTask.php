<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Database\UniqueConstraintViolationException;
use RuntimeException;
use Sifrious\Molly\Models\Task;

class NameTask
{
    public function handle(string $reference, string $nickname): Task
    {
        $task = Task::findOrRefuse($reference);
        $nickname = Task::validateNickname($nickname, $task->id);

        try {
            $task->update(['nickname' => $nickname]);
        } catch (UniqueConstraintViolationException $exception) {
            throw new RuntimeException('TASK_NAME_TAKEN: Another task already uses that name. Choose another name.', 0, $exception);
        }

        return $task->fresh();
    }
}
