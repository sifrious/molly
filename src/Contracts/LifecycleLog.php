<?php

namespace Sifrious\Molly\Contracts;

final class LifecycleLog
{
    /** @var array<string, LifecycleEvent> */
    private array $events = [];

    /** @var list<string> */
    private array $order = [];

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
     * The status the events describe. Events of an ignored type are skipped,
     * which is how a caller leaves out an approval the file claims and its own
     * record does not hold.
     *
     * @param  list<LifecycleEventType>  $ignored
     */
    public function displayStatus(string $taskId, array $ignored = []): DisplayStatus
    {
        $status = DisplayStatus::Pending;

        foreach ($this->events($taskId) as $event) {
            $type = $event->type();
            // A refused start created no run and left the task as it was.
            if ($type === null || $type === LifecycleEventType::StartRefused || in_array($type, $ignored, true)) {
                continue;
            }

            $status = match ($type) {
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
                LifecycleEventType::ApprovalResolved,
                LifecycleEventType::PullRequestOpened => DisplayStatus::Approved,
                LifecycleEventType::HandedOff => DisplayStatus::HandedOff,
                LifecycleEventType::Stopped => DisplayStatus::Stopped,
                LifecycleEventType::Failed => DisplayStatus::Failed,
                LifecycleEventType::Merged => DisplayStatus::Merged,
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
