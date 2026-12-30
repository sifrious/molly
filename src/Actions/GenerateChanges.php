<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\Validator;
use RuntimeException;
use Sifrious\Molly\Agents\AmpResponse;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\LocalOllama;
use Sifrious\Molly\Redaction\ModelInput;
use Sifrious\Molly\RejectedProposal;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Verification\PestTestAuthoring;
use Sifrious\Molly\Verification\ScopedApplicationClasses;
use Sifrious\Molly\Workspace;

class GenerateChanges
{
    public function __construct(
        private CollectRunKnowledge $knowledge,
        private CollectNativePhpKnowledge $nativephp,
        private CollectTarpitKnowledge $tarpit,
        private AmpResponse $amp,
        private PestTestAuthoring $pestTestAuthoring,
        private LocalOllama $ollama,
        private ModelInput $modelInput,
    ) {}

    /**
     * @param  array<string, string|null>  $files
     * @param  array<string, mixed>|null  $previousAttempt
     * @param  array<string, string|null>  $readOnlyFiles  context the model may read but not change, such as tests/Pest.php
     * @param  array<string, string|null>|null  $livewire  the workspace's Livewire layout, from LivewireLayout::toArray()
     * @param  list<string>  $implementationPaths  read-only inferred paths, not writable authoring files
     * @param  ?string  $workspace  the folder whose .env names the secrets to mask, besides those of this process
     * @return array{summary: string, files: list<array{path: string, content: string}>}
     */
    public function handle(string $prompt, array $files, string $testPath, RunSettings $settings, ?array $previousAttempt = null, bool $allowTestEdits = false, ?string $testDigest = null, array $readOnlyFiles = [], ?array $livewire = null, ?string $workspace = null, array $implementationPaths = []): array
    {
        $classes = $allowTestEdits && $workspace !== null
            ? new ScopedApplicationClasses(new Workspace($workspace), [...array_keys($files), ...$implementationPaths])
            : null;
        $input = json_encode($this->modelInput->mask([
            'task' => $prompt,
            'allowed_files' => $files,
            'required_test' => $testPath,
            ...($classes === null || $classes->hints === [] ? [] : ['implementation_classes' => $classes->hints]),
            'protected_test' => ['path' => $testPath, 'digest' => $testDigest, 'writable' => $allowTestEdits],
            ...($readOnlyFiles === [] ? [] : ['read_only_files' => $readOnlyFiles]),
            ...($livewire === null ? [] : ['livewire' => $livewire]),
            'laravel_knowledge' => $this->knowledge->handle($prompt, $files, $testPath),
            'nativephp_knowledge' => $this->nativephp->handle($prompt, $files, $testPath),
            'tarpit_knowledge' => $this->tarpit->handle($prompt, $files, $testPath),
            ...($previousAttempt === null ? [] : ['previous_attempt' => $previousAttempt]),
        ], $workspace), JSON_THROW_ON_ERROR);

        $proposal = $this->propose($input, $files, $testPath, $settings, $allowTestEdits, $classes);
        foreach ($proposal['files'] as $file) {
            $this->modelInput->assertNoMask($file['path'], $file['content'], $files[$file['path']]);
        }

        return $proposal;
    }

    /**
     * @param  array<string, string|null>  $files
     * @return array{summary: string, files: list<array{path: string, content: string}>}
     */
    private function propose(string $input, array $files, string $testPath, RunSettings $settings, bool $allowTestEdits, ?ScopedApplicationClasses $classes): array
    {
        return $this->validateProposal(
            $this->acquireProposal($input, $settings),
            $files,
            $testPath,
            $allowTestEdits,
            $classes,
        );
    }

    /**
     * ChangeWriter::make() resolves through the container, so an application
     * can bind a ChangeWriter subclass. validateProposal() still applies.
     *
     * @return array<string, mixed>
     */
    private function acquireProposal(string $input, RunSettings $settings): array
    {
        if ($settings->agent === 'amp') {
            return $this->amp->prompt(ChangeWriter::make(), $input, $settings);
        }

        if ($settings->agent === 'ollama') {
            return $this->ollama->prompt(ChangeWriter::make(), $input, $settings);
        }

        throw new RuntimeException('AGENT_INVALID: Choose amp or ollama for molly.agent.');
    }

    /**
     * @param  array<string, mixed>  $result
     * @param  array<string, string|null>  $files
     * @return array{summary: string, files: list<array{path: string, content: string}>}
     */
    private function validateProposal(array $result, array $files, string $testPath, bool $allowTestEdits, ?ScopedApplicationClasses $classes): array
    {
        $validator = Validator::make($result, [
            'summary' => ['required', 'string'],
            'files' => ['required', 'array', 'list', 'min:1'],
            'files.*' => ['required', 'array:path,content'],
            'files.*.path' => ['required', 'string', 'distinct:strict'],
            'files.*.content' => ['present', 'string'],
        ]);

        if ($validator->fails()) {
            throw $this->rejected($result, 'GENERATION_INVALID: The model did not return a valid change proposal: '.implode(' ', $validator->errors()->all()));
        }

        foreach ($result['files'] as $file) {
            if (! $allowTestEdits && $file['path'] === $testPath) {
                throw new RuntimeException('PROTECTED_TEST_CHANGED: The required Pest test is read-only for this implementation run.');
            }
            if (! array_key_exists($file['path'], $files)) {
                throw $this->rejected($result, 'GENERATION_INVALID: The model proposed a file outside the allowed paths: '.$file['path'].'.');
            }
            if ($allowTestEdits && $file['path'] === $testPath) {
                $this->pestTestAuthoring->assertAcceptable($file['content'], $classes);
            }
        }

        return ['summary' => $result['summary'], 'files' => $result['files']];
    }

    /**
     * @param  array<string, mixed>  $result
     */
    private function rejected(array $result, string $message): RejectedProposal
    {
        $files = [];
        foreach (is_array($result['files'] ?? null) ? $result['files'] : [] as $file) {
            $files[] = [
                'path' => is_array($file) && is_string($file['path'] ?? null) ? $file['path'] : null,
                'bytes' => is_array($file) && is_string($file['content'] ?? null) ? strlen($file['content']) : null,
            ];
        }

        return new RejectedProposal($message, [
            'sha256' => hash('sha256', json_encode($result, JSON_THROW_ON_ERROR)),
            'files' => $files,
        ]);
    }
}
