<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Complexity\Structure\ReviewObservations;
use Sifrious\Molly\Complexity\Structure\StructureEvidence;
use Throwable;

class MeasureStructure
{
    public function __construct(private StructureEvidence $structure) {}

    /**
     * Measure check F on the frozen snapshots the review reads and save the evidence. Returns
     * the observations the reviewer receives and the summary the run report keeps. Evidence
     * that cannot be saved is not given to the reviewer, which then reviews unmeasured and
     * says why.
     *
     * @param  array<string, ?string>  $before
     * @param  array<string, ?string>  $after
     * @return array{0: array<string, mixed>, 1: array<string, mixed>}
     */
    public function handle(array $before, array $after, string $evidenceDirectory): array
    {
        $result = $this->structure->compare($before, $after);
        $observations = ReviewObservations::from($result, $before, $after);
        try {
            $path = $this->structure->write($result, $evidenceDirectory);
            $saved = ['evidence_ref' => $path, 'evidence_digest' => hash_file('sha256', $path)];
        } catch (Throwable $exception) {
            $observations = ReviewObservations::unmeasured($before, $after, 'Structure evidence could not be saved: '.$exception->getMessage());
            $saved = ['evidence_ref' => null, 'evidence_digest' => null];
        }

        return [$observations, [...$observations, 'status' => $result->status->value, 'headline' => $result->headline, ...$saved]];
    }
}
