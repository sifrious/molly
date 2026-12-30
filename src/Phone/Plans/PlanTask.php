<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Tick;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class PlanTask
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.plan-task';

    public array $body;

    public function __construct(
        string $plan,
        string $workspace,
        array $old = [],
        public ?string $ref = null,
    ) {
        $this->body = [
            new Line('Choose the first task', 'HEADING'),
            new Line('Choose one small change from the plan. Saving a task does not start a run.'),
            new Field('What should Molly work on?', Press::set('prompt'), $old['prompt'] ?? '', 'Name the behavior and how the required test should verify the result. Limit 1000 UTF-8 bytes.', lines: 4),
            new Field('Task nickname, optional', Press::set('nickname'), $old['nickname'] ?? '', placeholder: 'health-check'),
            new Field('Linear ticket, optional', Press::set('ticket'), $old['ticket'] ?? '', 'When this task passes verification, Molly tells the hub that this ticket passed.', placeholder: 'MME-123'),
            new Field('Workspace directory', Press::set('workspace'), $old['workspace'] ?? $workspace),
            new Field('Files Molly may change', Press::set('paths'), $old['paths'] ?? '', 'One repository-relative path per line. Do not include the required Pest test.', lines: 3),
            new Field('Required Pest test file', Press::set('test_path'), $old['test_path'] ?? '', 'A PHP file under tests/. The implementation writer cannot change this test unless you opt in below.'),
            new Tick('Allow this task to edit the required Pest test', Press::set('allow_test_edits'), (bool) ($old['allow_test_edits'] ?? false), 'This weaker trust model is not the default. The journal records the choice.'),
            new Button('Save task from plan', Press::call('task', $plan)),
        ];
    }
}
