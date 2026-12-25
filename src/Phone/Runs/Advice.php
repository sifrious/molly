<?php

namespace Sifrious\Molly\Phone\Runs;

use Sifrious\Molly\Phone\Base\Code;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Advice
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.advice';

    public Stack $content;

    public function __construct(string $taskId, string $task, array $advice)
    {
        $provider = $advice['provider'];

        $this->content = new Stack([
            new Line('Back to '.$task, 'LINK', Press::open('/molly/tasks/'.$taskId)),
            new Heading('Next step for '.$task, lede: $advice['reason']),
            new Facts([
                'Suggested next step' => ucfirst($advice['next_action']),
                'Task status when checked' => $advice['observed']['task_status'],
                'Attempts used' => $advice['observed']['attempt_count'].' of '.($advice['observed']['max_attempts'] ?? 'an invalid limit'),
                'Retry permitted' => $advice['retry_allowed'] ? 'Yes' : 'No',
                'Checked at' => $advice['recorded_at'],
                'Advice saved with the run' => $advice['persisted'] ? 'Yes' : 'No',
            ]),
            $advice['command'] ? ['When you are ready, run:', new Code($advice['command'])] : null,
            new Line('Semantic evaluation', 'HEADING'),
            self::evaluation($advice),
            new Facts([
                'Provider' => $provider['name'] ?? 'unset',
                'Provider status' => ucfirst(self::words($provider['status'] ?? null)),
                'Provider reason' => ucfirst(self::words($provider['reason'] ?? null)),
            ]),
            empty($provider['model']) ? null : 'Model: '.$provider['model'],
            $advice['confidence'] === null ? null : 'Provider confidence: '.$advice['confidence'].'. This describes the returned choice distribution, not the probability that the advice is correct.',
            'Advice does not start or retry work. The task must still pass Pest, Tarpit review, and the required measurement checks.',
            $advice['run_id'] ? new Line('Read the run evidence', 'LINK', Press::open('/molly/runs/'.$advice['run_id'])) : null,
            new Fold('Recorded advice', new Code(json_encode($advice, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE))),
        ]);
    }

    private static function evaluation(array $advice): string
    {
        $status = $advice['provider']['status'] ?? '';
        $reason = $advice['provider']['reason'] ?? '';

        return match (true) {
            ($advice['status'] ?? '') === 'evaluated' => ($advice['provider']['name'] ?? 'unset').' returned a choice from the allowed options.',
            $status === 'disabled' || $reason === 'disabled' => 'Jev classification is disabled. Molly used saved task state and checks only.',
            $status === 'unavailable' || in_array($reason, ['invalid_config', 'provider_unavailable', 'capability_missing', 'provider_error'], true) => 'No usable provider recommendation was available ('.self::words($reason ?: null).'). Molly used saved task state and checks only.',
            $reason === 'low_confidence' => 'Provider confidence was below the configured threshold. Molly kept deterministic guidance from saved task state and checks.',
            default => 'Molly used saved task state and checks. No usable model recommendation was applied.',
        };
    }

    private static function words(?string $code): string
    {
        return str_replace('_', ' ', $code ?? 'unavailable');
    }
}
