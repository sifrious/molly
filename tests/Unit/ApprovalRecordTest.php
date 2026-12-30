<?php

/*
 * Only molly:approve approves a task. The approval is the row of approval_resolved with the digest of the
 * files, and ReadDisplayStatus compares the two. A second writer of that row, a second reader of the status,
 * or a decision that asks the file in the workspace would open a way around it.
 */

require_once __DIR__.'/../Support/SourceCode.php';

function pullRequestEventUsePattern(string $type): string
{
    // Skip a typed equality read or the exact two-event selector passed to the read-side log.
    return '/\\$event->type\\(\\) === LifecycleEventType::'.$type.'\\b(*SKIP)(*F)'
        .'|return \\$this->logs\\(\\$tasks, \\[LifecycleEventType::PullRequestOpened->value, LifecycleEventType::Merged->value\\]\\);(*SKIP)(*F)'
        .'|LifecycleEventType::'.$type.'\\b/';
}

function linkedPullRequestUsePattern(): string
{
    // The recordedPullRequest call here returns a display value; it is not a source update.
    return '/return \\[ \'task\' => \\$task, \'display_status\' => \\$snapshot\\[\'status\'\\]->value, '
        .'\'linked_pr\' => \\$this->recordedPullRequest\\(\\$task, \\$snapshot\\[\'lifecycle\'\\]\\),(*SKIP)(*F)'
        .'|\'linked_pr\' => (?!null|\\$inspection|\\$this->linkedPr)/';
}

it('asks for the status of a task in ReadDisplayStatus only', function (): void {
    expect(array_keys(mollySourceMatches('/->displayStatus\(/')))->toBe(['Actions/ReadDisplayStatus.php'])
        ->and(array_keys(mollySourceMatches('/DisplayStatus::withoutEvents\(/')))->toBe(['Actions/ReadDisplayStatus.php']);
});

it('reads the history with the lines of the file only to show it, and to number a seam event', function (): void {
    expect(array_keys(mollySourceMatches('/(?:lifecycle|lifecycleEvents|events|RecordLifecycleEvent::class\))->load\(/')))
        ->toBe(['Actions/ExportTaskJournal.php', 'Actions/ReadWork.php', 'Actions/RecordSeamEvent.php']);
});

it('saves an approval in ApproveTask only', function (): void {
    // LifecycleLog and ReadDisplayStatus read the type. FactoryProjector and FactoryField only read
    // the approval event and its approved digest to show them on a Factory card. They save nothing.
    expect(array_keys(mollySourceMatches('/\bApprovalResolved\b/')))->toBe(['Actions/ApproveTask.php', 'Actions/ReadDisplayStatus.php', 'Contracts/LifecycleEventType.php', 'Contracts/LifecycleLog.php'])
        ->and(mollyMethodsMatching('/->handle\([^;]*LifecycleEventType::ApprovalResolved\b/'))->toBe(['Actions/ApproveTask.php' => ['handle']])
        ->and(array_keys(mollySourceMatches('/\'approved_digest\'/')))->toBe(['Actions/ApproveTask.php', 'Contracts/LifecycleLog.php', 'Factory/FactoryProjector.php'])
        // The word itself, or a type made from a word, would get around the line above.
        ->and(array_keys(mollySourceMatches('/approval_resolved/')))->toBe(['Contracts/LifecycleEventType.php', 'Factory/FactoryField.php', 'Factory/FactoryProjector.php'])
        ->and(array_keys(mollySourceMatches('/LifecycleEventType::(?:from|tryFrom|cases)\(/')))->toBe(['Contracts/LifecycleEvent.php']);
});

it('records a pull request and a merge in their own actions only', function (string $type, string $action): void {
    expect(mollyMethodsMatching('/->handle\([^;]*LifecycleEventType::'.$type.'\b/'))->toBe(['Actions/'.$action.'.php' => ['handle']])
        ->and(array_keys(mollySourceMatches(pullRequestEventUsePattern($type))))->toBe(['Actions/'.$action.'.php', 'Contracts/LifecycleLog.php']);
})->with([['PullRequestOpened', 'RecordPullRequestOpened'], ['Merged', 'RecordMerged']]);

it('records no approval, pull request or merge for a seam', function (): void {
    // RecordSeamEvent takes any type, so every caller is here with the types that it hands over.
    $handed = [];
    foreach (mollySourceCode() as $file => $code) {
        if (str_contains($code, 'RecordSeamEvent $events') && preg_match_all('/events->handle\(\$revision, \$attempt, ([^;]*);/', $code, $found) > 0) {
            preg_match_all('/LifecycleEventType::(\w+)/', implode(' ', $found[1]), $types);
            $handed[$file] = $types[1];
        }
    }

    expect($handed)->toBe([
        'Actions/AcknowledgeSeamHandoff.php' => ['HandoffRequested', 'HandoffAcknowledged'],
        'Actions/ExecuteSeamStep.php' => ['CommandStarted'],
        'Actions/RecordSeamAttempt.php' => ['ArtifactRecorded', 'CheckRecorded', 'CommandCompleted', 'CommandFailed'],
        'Actions/RequestSeamStep.php' => ['CommandRequested'],
    ])->and(array_keys(mollySourceMatches('/\bRecordSeamEvent \$/')))->toBe(array_keys($handed));
});

it('makes a row from a recorded event only, never from a line of the file', function (): void {
    expect(array_keys(mollySourceMatches('/\bLifecycleEventRow::(?!where|query)\w+\(/')))->toBe(['Actions/RecordLifecycleEvent.php'])
        ->and(mollySourceMatches('/\bLifecycleEventRow::(?:create|createOrFirst|firstOrCreate|updateOrCreate|insert|upsert|forceCreate)\w*\(/'))->toBe(['Actions/RecordLifecycleEvent.php' => ['LifecycleEventRow::createOrFirst(']])
        ->and(mollySourceMatches('/\bLifecycleEventRow::(?:where|query)[^;]*->(?:update|delete|insert|upsert|create)\w*\(/'))->toBe([])
        ->and(array_keys(mollySourceMatches('/molly_lifecycle_events/')))->toBe(['Actions/CheckEnvironment.php', 'Factory/FactoryRecordKind.php', 'Models/LifecycleEventRow.php'])
        ->and(array_keys(mollySourceMatches('/lifecycle\.jsonl/')))->toBe(['Actions/RecordLifecycleEvent.php', 'Actions/RecordSeamEvent.php', 'Journal/JournalRenderer.php']);
});

it('links a pull request to a task only where one is recorded', function (): void {
    // TaskSourceWriterTest keeps every other way to write a source out.
    expect(mollySourceMatches(linkedPullRequestUsePattern()))->toBe([
        'Actions/RecordMerged.php' => ['\'linked_pr\' => '],
        'Actions/RecordPullRequestOpened.php' => ['\'linked_pr\' => '],
    ])->and(mollyMethodsMatching('/->changeSource\([^;]*linked_pr/'))->toBe([
        'Actions/RecordMerged.php' => ['handle'],
        'Actions/RecordPullRequestOpened.php' => ['handle'],
    ])->and(mollySourceMatches('/\[\'linked_pr\'\](?:\[[^\]]*\])* = /'))->toBe([]);
});

it('distinguishes narrow PR projections from writes in the same source', function (): void {
    $projection = 'if ($event->type() === LifecycleEventType::Merged) {} '
        .'return $this->logs($tasks, [LifecycleEventType::PullRequestOpened->value, LifecycleEventType::Merged->value]);';
    $write = '$events->handle($task, LifecycleEventType::Merged);';
    expect(preg_match(pullRequestEventUsePattern('Merged'), $projection))->toBe(0)
        ->and(preg_match(pullRequestEventUsePattern('Merged'), $projection.$write, $matches))->toBe(1)
        ->and($matches)->toBe(['LifecycleEventType::Merged']);

    $projection = 'return [ \'task\' => $task, \'display_status\' => $snapshot[\'status\']->value, '
        .'\'linked_pr\' => $this->recordedPullRequest($task, $snapshot[\'lifecycle\']), ];';
    $write = '$task->changeSource([\'linked_pr\' => $this->recordedPullRequest($task, $snapshot[\'lifecycle\'])]);';
    expect(preg_match(linkedPullRequestUsePattern(), $projection))->toBe(0)
        ->and(preg_match(linkedPullRequestUsePattern(), $projection.$write, $matches))->toBe(1)
        ->and($matches)->toBe(["'linked_pr' => "]);
});
