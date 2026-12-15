<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Models\Task;

class DigestTaskFiles
{
    public function handle(Task $task): string
    {
        return '';
    }

    public static function of(array $hashes): string
    {
        return '';
    }
}
