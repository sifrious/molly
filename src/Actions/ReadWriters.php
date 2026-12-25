<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Database\QueryException;
use RuntimeException;
use Sifrious\Molly\Models\Orb;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Settings\AllowedProviders;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Work\Writer;

/** Who writes changes on this machine: the agent of saved tasks, the model of the loop, and each Orb. */
class ReadWriters
{
    public function __construct(
        private ResolveEffectiveRunConfig $settings,
        private ReadLoopRuns $runs,
    ) {}

    /**
     * The writer of a task: what its latest run used, or what its next run will use.
     *
     * @return array{name: string, kind: string, label: string, detail: string, orb: string|null}
     */
    public function ofTask(Task $task, ?Run $run): array
    {
        if ($run !== null) {
            return $this->ofRun($run);
        }
        $settings = $this->next($task->settingsOverrides());

        return Writer::describe($settings?->agent, $settings?->model);
    }

    /** @return array{name: string, kind: string, label: string, detail: string, orb: string|null} */
    public function ofRun(Run $run): array
    {
        $orb = $run->report['execution_target']['orb']['name'] ?? null;
        $settings = is_array($run->effective_config) ? RunSettings::fromEffectiveConfig($run->effective_config) : null;

        return Writer::describe($settings?->agent, $settings?->model, is_string($orb) ? $orb : null);
    }

    /**
     * One row for each writer, with what uses it.
     *
     * @return list<array{name: string, kind: string, label: string, detail: string, orb: string|null, use: string, ready: bool}>
     */
    public function handle(): array
    {
        $rows = [];
        $settings = $this->next();
        $tasks = Writer::describe($settings?->agent, $settings?->model);
        $allowed = $settings === null || AllowedProviders::refusal($settings->agent) === null;
        $note = $allowed ? '' : '; MOLLY_PROVIDERS does not allow it';
        $loop = $this->runs->handle(1)[0]['writer'] ?? null;

        if ($loop === $tasks) {
            $rows[] = [...$tasks, 'use' => 'Saved tasks and loop runs'.$note, 'ready' => $allowed];
        } else {
            $rows[] = [...$tasks, 'use' => 'Saved tasks'.$note, 'ready' => $allowed];
            if ($loop !== null) {
                $rows[] = [...$loop, 'use' => 'Loop runs', 'ready' => true];
            }
        }
        if ($settings?->agent === 'ollama' && AllowedProviders::refusal('amp') === null) {
            $rows[] = [...Writer::describe('amp'), 'use' => 'Not in use; php artisan molly:setup --agent=amp switches to it', 'ready' => false];
        }

        return [...$rows, ...$this->orbs()];
    }

    /** @param  array<string, mixed>  $overrides */
    private function next(array $overrides = []): ?RunSettings
    {
        try {
            return $this->settings->handle($overrides);
        } catch (RuntimeException) {
            // The readiness checks report a broken settings file.
            return null;
        }
    }

    /** @return list<array<string, mixed>> */
    private function orbs(): array
    {
        try {
            return Orb::query()->whereNull('revoked_at')->orderBy('name')->get()->map(fn (Orb $orb): array => [
                ...Writer::describe($orb->runtime, $orb->model, $orb->name),
                'use' => ucfirst($orb->availability()).($orb->activeTask() === null ? '' : ', holds '.$orb->activeTask()->reference()),
                'ready' => in_array($orb->availability(), ['available', 'busy'], true) && AllowedProviders::refusal($orb->runtime) === null,
            ])->all();
        } catch (QueryException) {
            // The health checks report missing tables.
            return [];
        }
    }
}
