<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Models\Task;

class ShowTask
{
    /**
     * The task with its runs; refuses a name or ID that no task has.
     */
    public function handle(string $id): Task
    {
        return Task::findOrRefuse($id)->load('runs');
    }
}
