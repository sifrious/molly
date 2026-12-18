<?php

namespace Sifrious\Molly\Contracts;

use Throwable;

final class LifecycleLog
{
    /** @var array<string, LifecycleEvent> */
    private array $events = [];

    /** @var list<string> */
    private array $order = [];

    public static function fromText(string $text): self
    {
        $log = new self;
        foreach (explode("\n", $text) as $line) {
            if (trim($line) === '') {
                continue;
            }
            try {
                $log->recordJson($line);
            } catch (Throwable) {
                continue;
            }
        }

        return $log;
    }

    /**
     * The history of a workspace as people see it: first the events that only
     * the file holds, in the order of the file, then every recorded event in
     * the order it was recorded. A recorded event wins over a line with the
     * same ID and is shown as it was recorded.
     *
     * @param  iterable<LifecycleEvent>  $recorded  in the order they were recorded
     */
    public static function history(string $text, iterable $recorded): self
    {
        $file = self::fromText($text);
        $recordedLog = new self;
        foreach ($recorded as $event) {
            $recordedLog->record($event);
        }
        $log = new self;
        foreach ($file->events() as $event) {
            if (! $recordedLog->contains($event->eventId)) {
                $log->record($event);
            }
        }
        foreach ($recordedLog->events() as $event) {
            $log->record($event);
        }

        return $log;
    }

    /**
     * Returns the text to append to a lifecycle file so that it holds every
     * recorded event. It can start with a newline when a crash cut the last
     * line of the file short, so the first new event gets its own line.
     *
     * @param  iterable<LifecycleEvent>  $recorded  in the order they were recorded
     */
    public static function missingFrom(string $text, iterable $recorded): string
    {
        $log = self::fromText($text);
        $missing = '';
        foreach ($recorded as $event) {
            if ($log->contains($event->eventId)) {
                continue;
            }
            $missing .= $event->toJson()."\n";
        }
        if ($missing === '') {
            return '';
        }
        if ($text !== '' && ! str_ends_with($text, "\n")) {
            $missing = "\n".$missing;
        }

        return $missing;
    }

    public function record(LifecycleEvent $event): bool
    {
        if (isset($this->events[$event->eventId])) {
            return false;
        }

        $this->events[$event->eventId] = $event;
        $this->order[] = $event->eventId;

        return true;
    }

    public function recordJson(string $json): bool
    {
        return $this->record(LifecycleEvent::fromJson($json));
    }

    /** @return list<LifecycleEvent> */
    public function events(?string $taskId = null): array
    {
        $events = [];
        foreach ($this->order as $eventId) {
            $event = $this->events[$eventId];
            if ($taskId === null || $event->taskId === $taskId) {
                $events[] = $event;
            }
        }

        return $events;
    }

    /**
     * Gives the status that the events of the task say, or `null` when none of
     * them says one. `$digest` is the digest of the files that an approval covers,
     * as they are now; an approval counts while it has the same digest, and after
     * the pull request was recorded.
     */
    public function displayStatus(string $taskId, ?string $digest = null): ?DisplayStatus
    {
        $status = null;

        foreach ($this->events($taskId) as $event) {
            $status = match ($event->type()) {
                LifecycleEventType::Created,
                LifecycleEventType::TestLocked => DisplayStatus::Pending,
                LifecycleEventType::WorkspacePrepared => DisplayStatus::Preparing,
                LifecycleEventType::DispatchRequested,
                LifecycleEventType::AgentStarted,
                LifecycleEventType::ProposalReceived,
                LifecycleEventType::EditsAccepted,
                LifecycleEventType::EditsRejected,
                LifecycleEventType::VerificationStarted,
                LifecycleEventType::VerificationFinished,
                LifecycleEventType::RetryScheduled,
                LifecycleEventType::Recovered => DisplayStatus::Running,
                LifecycleEventType::ApprovalRequested => DisplayStatus::AwaitingApproval,
                LifecycleEventType::ApprovalResolved => $digest !== null && ($event->payload['approved_digest'] ?? null) === $digest
                    ? DisplayStatus::Approved
                    : DisplayStatus::AwaitingApproval,
                LifecycleEventType::PullRequestOpened => DisplayStatus::Approved,
                LifecycleEventType::HandedOff => DisplayStatus::HandedOff,
                LifecycleEventType::Stopped => DisplayStatus::Stopped,
                LifecycleEventType::Failed => DisplayStatus::Failed,
                LifecycleEventType::Merged => DisplayStatus::Merged,
                // A refused start created no run and left the task as it was.
                LifecycleEventType::StartRefused,
                null,
                LifecycleEventType::CommandRequested,
                LifecycleEventType::CommandStarted,
                LifecycleEventType::CommandCompleted,
                LifecycleEventType::CommandFailed,
                LifecycleEventType::CheckRecorded,
                LifecycleEventType::ArtifactRecorded,
                LifecycleEventType::RecommendationRecorded,
                LifecycleEventType::HandoffRequested,
                LifecycleEventType::HandoffAcknowledged => $status,
            };
        }

        return $status;
    }

    public function dispatchDecision(string $taskId, string $runId): DispatchDecision
    {
        $requested = false;
        $accepted = false;

        foreach ($this->events($taskId) as $event) {
            if ($event->runId !== $runId) {
                continue;
            }

            $type = $event->type();
            if ($type === LifecycleEventType::DispatchRequested) {
                $requested = true;
            }
            if ($type === LifecycleEventType::AgentStarted) {
                $accepted = true;
            }
        }

        if ($accepted) {
            return DispatchDecision::AlreadyAccepted;
        }

        if ($requested) {
            return DispatchDecision::Unconfirmed;
        }

        return DispatchDecision::Needed;
    }

    public function contains(string $eventId): bool
    {
        return isset($this->events[$eventId]);
    }

    public function latestOf(string $taskId, LifecycleEventType $type): ?LifecycleEvent
    {
        $latest = null;
        foreach ($this->events($taskId) as $event) {
            if ($event->type() === $type) {
                $latest = $event;
            }
        }

        return $latest;
    }
}
