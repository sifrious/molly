<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\Validator;
use RuntimeException;
use Sifrious\Molly\Agents\AmpResponse;
use Sifrious\Molly\Agents\LocalOllama;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Complexity\Structure\ReviewObservations;
use Sifrious\Molly\Redaction\ModelInput;
use Sifrious\Molly\Settings\RunSettings;

class ReviewChanges
{
    public function __construct(private AmpResponse $ampResponse, private LocalOllama $ollama, private ModelInput $modelInput) {}

    /**
     * Review the change with the structure observations measured from these exact snapshots.
     * Without observations the review still runs, and its `structure` says it was unmeasured
     * and why. Observations for other contents are refused before the model is asked.
     *
     * @param  array<string, string|null>  $before
     * @param  array<string, string>  $after
     * @param  array<string, mixed>|null  $structure  a ReviewObservations packet for $before and $after
     * @return array{checks: array<string, array{status: string, evidence: string}>, findings: list<array{code: string, classification: string, severity: string, path: string, line: int, problem: string, recommendation: string, observations?: list<string>}>, structure: array<string, mixed>}
     */
    public function handle(string $prompt, array $before, array $after, RunSettings $settings, ?string $workspace = null, ?array $structure = null): array
    {
        $structure ??= ReviewObservations::unmeasured($before, $after, 'No structure observations were supplied, so check F was reviewed from the files alone.');
        $problem = ReviewObservations::problem($structure, $before, $after);
        if ($problem !== null) {
            throw new RuntimeException($problem);
        }
        $input = json_encode($this->modelInput->mask(['task' => $prompt, 'structure' => $structure, 'before' => $before, 'after' => $after], $workspace), JSON_THROW_ON_ERROR);
        $result = $this->acquireReviewResult($input, $settings);
        $this->validate($result, $after, $structure);

        return ['checks' => $result['checks'], 'findings' => $result['findings'], 'structure' => ReviewObservations::summary($structure, $result['findings'])];
    }

    /**
     * Acquire Amp or Ollama review payload; validation stays separate.
     *
     * @return array<string, mixed>
     */
    private function acquireReviewResult(string $input, RunSettings $settings): array
    {
        if ($settings->agent === 'amp') {
            return $this->ampResponse->prompt(TarpitReviewer::make(), $input, $settings);
        }

        if ($settings->agent === 'ollama') {
            return $this->ollama->prompt(TarpitReviewer::make(), $input, $settings);
        }

        throw new RuntimeException('AGENT_INVALID: Choose amp or ollama for molly.agent.');
    }

    /**
     * @param  array<string, mixed>  $review
     * @param  array<string, string>|null  $after
     * @param  array<string, mixed>|null  $structure  the observations the review was given
     */
    public function passed(array $review, ?array $after = null, ?array $structure = null): bool
    {
        return $this->hasValidStructure($review)
            && ($after === null || $this->findingsMatchFiles($review, $after))
            && ($structure === null || $this->matchesObservations($review, $structure))
            && ! collect($review['findings'])->contains(fn (array $finding): bool => $finding['severity'] === 'blocking');
    }

    /** @param array<string, mixed> $result
     * @param  array<string, string>  $after
     * @param  array<string, mixed>  $structure
     */
    private function validate(array $result, array $after, array $structure): void
    {
        if (! $this->hasValidStructure($result) || ! $this->findingsMatchFiles($result, $after) || ! ReviewObservations::citationsMatch($result['findings'], $structure)) {
            $this->invalid();
        }
    }

    /**
     * Every cited observation is one the review was given, and when the review records the
     * observations it was given, they are these.
     *
     * @param  array<string, mixed>  $review
     * @param  array<string, mixed>  $structure
     */
    private function matchesObservations(array $review, array $structure): bool
    {
        return ReviewObservations::citationsMatch($review['findings'], $structure)
            && (! isset($review['structure']) || ($review['structure']['scope_digest'] ?? null) === ($structure['scope_digest'] ?? null));
    }

    /** @param array<string, mixed> $result */
    private function hasValidStructure(array $result): bool
    {
        $rules = [
            'checks' => ['required', 'array:A,B,C,D,E,F,G'],
            'findings' => ['present', 'array', 'list'],
            'findings.*' => ['array:code,classification,severity,path,line,problem,recommendation,observations'],
            'findings.*.code' => ['required', 'in:A,B,C,D,E,F,G'],
            'findings.*.classification' => ['required', 'in:essential,accidental,pragmatic'],
            'findings.*.severity' => ['required', 'in:blocking,warning'],
            'findings.*.path' => ['required', 'string'],
            'findings.*.line' => ['required', 'integer', 'min:1'],
            'findings.*.problem' => ['required', 'string'],
            'findings.*.recommendation' => ['required', 'string'],
            'findings.*.observations' => ['sometimes', 'array', 'list'],
            'findings.*.observations.*' => ['string'],
        ];
        foreach (range('A', 'G') as $code) {
            $rules["checks.$code"] = ['required', 'array:status,evidence'];
            $rules["checks.$code.status"] = ['required', 'in:clean,findings'];
            $rules["checks.$code.evidence"] = ['required', 'string'];
        }
        if (Validator::make($result, $rules)->fails()) {
            return false;
        }
        foreach ($result['findings'] as $finding) {
            if (! is_int($finding['line'])) {
                return false;
            }
        }
        foreach (range('A', 'G') as $code) {
            $hasFindings = in_array($code, array_column($result['findings'], 'code'), true);
            if (($result['checks'][$code]['status'] === 'findings') !== $hasFindings) {
                return false;
            }
        }

        return true;
    }

    /** @param array<string, mixed> $result
     * @param  array<string, string>  $after
     */
    private function findingsMatchFiles(array $result, array $after): bool
    {
        foreach ($result['findings'] as $finding) {
            if (! array_key_exists($finding['path'], $after)
                || $finding['line'] > substr_count($after[$finding['path']], "\n") + 1
                || ($finding['severity'] === 'blocking' && $finding['classification'] !== 'accidental')) {
                return false;
            }
        }

        return true;
    }

    private function invalid(): never
    {
        throw new RuntimeException('REVIEW_INVALID: The model did not return a complete, consistent review of the supplied files and observations.');
    }
}
