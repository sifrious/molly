<?php

namespace Sifrious\Molly\Work;

/**
 * Who writes the changes of a run, in the words the pages use: a local model in Ollama, or a cloud
 * model behind its command-line tool. Either can work on an Orb.
 */
final class Writer
{
    /**
     * @param  string|null  $agent  ollama or amp, as molly.agent and an Orb's runtime name it
     * @param  string|null  $orb  the name of the Orb the work is placed on
     * @return array{name: string, kind: string, label: string, detail: string, orb: string|null}
     */
    public static function describe(?string $agent, ?string $model = null, ?string $orb = null): array
    {
        [$name, $kind, $label, $detail] = match ($agent) {
            'ollama' => [
                $model === null ? 'A local model' : self::short($model),
                'local',
                'Local model',
                $model === null ? 'Runs in Ollama on this machine. The run does not name the model.' : $model.' in Ollama on this machine.',
            ],
            'amp' => ['Amp', 'cloud', 'Cloud model', 'Runs in the cloud through the Amp command-line tool. Amp picks the model.'],
            null => ['Not recorded', 'unknown', 'Not recorded', 'The run does not say which model wrote it.'],
            default => [$agent, 'unknown', 'Unknown', $agent.' is not an agent Molly can run.'],
        };

        return ['name' => $name, 'kind' => $kind, 'label' => $label, 'detail' => $detail, 'orb' => $orb];
    }

    /** The name and size of an Ollama model: nemotron-3.5-super:120b-a12b-nvfp4 is nemotron-3.5-super:120b. */
    public static function short(string $model): string
    {
        $name = basename($model);

        return preg_match('/^[^:]+:\d+(?:\.\d+)?[bm](?=-|$)/i', $name, $match) === 1 ? $match[0] : preg_replace('/:latest$/', '', $name);
    }

    /** The model a molly-core workflow names. Its patch stage is the only one with a model. */
    public static function inWorkflow(string $workflow): ?string
    {
        return preg_match('/\bmodel:\s*["\']?([^"\',}\s]+)/', $workflow, $match) === 1 ? $match[1] : null;
    }
}
