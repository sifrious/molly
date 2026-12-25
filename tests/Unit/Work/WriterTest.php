<?php

use Sifrious\Molly\Work\Writer;

it('names who writes a change and where that runs', function (?string $agent, ?string $model, array $expected) {
    expect(Writer::describe($agent, $model))->toMatchArray($expected);
})->with([
    'a local model' => ['ollama', 'nemotron-3.5-super:120b-a12b-nvfp4', ['name' => 'nemotron-3.5-super:120b', 'kind' => 'local', 'detail' => 'nemotron-3.5-super:120b-a12b-nvfp4 in Ollama on this machine.']],
    'a local model without a name' => ['ollama', null, ['name' => 'A local model', 'kind' => 'local']],
    'a cloud model' => ['amp', null, ['name' => 'Amp', 'kind' => 'cloud', 'label' => 'Cloud model']],
    'an agent Molly cannot run' => ['other', 'x', ['name' => 'other', 'kind' => 'unknown']],
    'nothing recorded' => [null, null, ['name' => 'Not recorded', 'kind' => 'unknown']],
]);

it('shortens a model to its name and size', function (string $model, string $short) {
    expect(Writer::short($model))->toBe($short);
})->with([
    ['qwen3-coder:30b', 'qwen3-coder:30b'],
    ['registry.example/team/qwen3:1.7b-q4_K_M', 'qwen3:1.7b'],
    ['llama4:latest', 'llama4'],
    ['devstral:small', 'devstral:small'],
]);

it('reads the model from a workflow', function () {
    expect(Writer::inWorkflow('  - { id: implement, uses: agent.patch, model: "qwen3:30b", max_attempts: 2 }'))->toBe('qwen3:30b')
        ->and(Writer::inWorkflow("  model: qwen3:30b\n"))->toBe('qwen3:30b')
        ->and(Writer::inWorkflow('stages: []'))->toBeNull();
});
