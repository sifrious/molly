<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class HealthChecks
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.health-checks';

    private const array CHECKS = ['failed' => 'Failed', 'unknown' => 'Unknown', 'passed' => 'Passed'];

    public Plate $body;

    public function __construct(
        ?array $health,
        string $readinessUrl,
        bool $checking = false,
        public ?string $ref = null,
    ) {
        $rows = ['failed' => [], 'unknown' => [], 'passed' => []];
        foreach ($health ?? [] as $check) {
            $rows[$check['status']][] = new Row([
                new Wrap([new Line($check['name'], 'STRONG'), new Chip(self::CHECKS[$check['status']], $check['status'])]),
                new Line($check['message'], 'SOFT'),
            ]);
        }
        $open = [...$rows['failed'], ...$rows['unknown']];

        $this->body = new Plate('Health checks', [
            $health === null ? new Line('Running the checks.', 'MUTED') : null,
            $open === [] ? null : new Rows($open),
            $rows['passed'] === [] ? null : new Fold(count($rows['passed']).' passed', new Rows($rows['passed'])),
            $health === null ? null : [
                new Line('Unknown means Molly did not measure it.', 'MUTED'),
                new Line('Check another workspace', 'LINK', Press::open($readinessUrl)),
            ],
        ], new Button($checking ? 'Checking' : 'Check again', Press::call('checkHealth'), ghost: true, disabled: $health === null || $checking));
    }
}
