<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Readiness
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.readiness';

    private const array RESULTS = ['failed' => 'Failed', 'unknown' => 'Unknown', 'passed' => 'Passed'];

    public array $body;

    public function __construct(
        string $workspace,
        bool $ready = false,
        ?array $checks = null,
        ?string $error = null,
        public ?string $ref = null,
    ) {
        $groups = array_fill_keys(array_keys(self::RESULTS), []);
        foreach ($checks ?? [] as $check) {
            $groups[isset(self::RESULTS[$check['status']]) ? $check['status'] : 'unknown'][] = $check;
        }
        $this->body = [
            new Heading(
                'Ready to run?',
                match (true) {
                    $error !== null => 'Workspace not found',
                    $ready => 'No failed checks',
                    default => count($groups['failed']).' failed',
                },
                'The checks of php artisan molly:doctor for one workspace, except the database write probe. Refresh reads the checks again. It does not install a model, start a task, or write a plan row.',
            ),
            new Plate(body: [
                new Field('Workspace', Press::set('workspace'), $workspace, 'An existing Laravel project directory. The same path a task stores as its workspace.'),
                new Button('Refresh checks', Press::call('show')),
            ]),
            match (true) {
                $error !== null => new Notice($error, true),
                $ready => new Notice('This workspace has no failed checks. A check marked Unknown was not measured, and Unknown is not a pass.'),
                default => new Notice('This workspace needs action. Read the next step on each failed check.', true),
            },
            ...($checks === null ? [] : [
                new Wrap(array_map(fn (string $status) => new Chip(count($groups[$status]).' '.self::RESULTS[$status], $status), array_keys(self::RESULTS))),
                ...array_map(self::group(...), array_keys(array_filter($groups)), array_filter($groups)),
                new Line('Unknown means Molly did not measure it. Run history stays Unknown here because this page does not insert a row. php artisan molly:doctor --workspace='.$workspace.' runs that probe and rolls it back.', 'MUTED'),
            ]),
        ];
    }

    private static function group(string $status, array $checks): Plate
    {
        return new Plate(self::RESULTS[$status], new Rows(array_map(fn (array $check) => new Row(new Line($check['name'], 'STRONG'), [
            'Result' => new Chip(self::RESULTS[$status], $status),
            $status === 'passed' ? 'What Molly found' : 'Next step' => $check['message'],
            'Code' => new Line($check['code'], 'MONO'),
        ]), $checks)), new Line((string) count($checks), 'MUTED'));
    }
}
