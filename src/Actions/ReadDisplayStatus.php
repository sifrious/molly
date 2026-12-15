<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Collection;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Models\Task;

class ReadDisplayStatus
{
    public function handle(Task $task): DisplayStatus
    {
        return DisplayStatus::Pending;
    }

    public function ofTasks(Collection $tasks): array
    {
        return [];
    }
}
