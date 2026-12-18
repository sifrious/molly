<?php

/*
 * CreateTask writes the source of a new task, and Task::changeSource changes it after that. It reads
 * the row as it is at that moment, so a second writer would undo what another process just saved.
 */

require_once __DIR__.'/../Support/SourceCode.php';

it('changes the source of a task in Task::changeSource only', function (): void {
    // A call that hands over a source: to a model, or to TransitionTask as one of the columns.
    $write = '/(?:\$\w+|\b[A-Z]\w+)(?:->\w+)*(?:->|::)'
        .'(?:update|updateQuietly|updateOrCreate|fill|forceFill|setAttribute|create|forceCreate|firstOrCreate|insert|upsert|handle)'
        .'\((?:[^;{}]*[\[ (])?\'source(?:->[^\']*)?\'(?: =>|,)/';
    $assign = '/\$[\w>-]+->source(?:\[[^;=]*\])? = [^;]*;/';

    expect(array_keys([...mollySourceMatches($write), ...mollySourceMatches($assign)]))->toBe(['Actions/CreateTask.php', 'Models/Task.php']);
});
