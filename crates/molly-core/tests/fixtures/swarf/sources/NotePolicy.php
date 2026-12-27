<?php

namespace App\Policies;

class NotePolicy
{
    public function create($user): bool
    {
        return $user->canCreateNotes();
    }
}
