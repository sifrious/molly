<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Choice;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class LoopStudio
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.loop-studio';

    private const array STAGES = ['all' => 'All', 'implement' => 'Initial implement', 'repair' => 'Repair attempt'];

    public array $body;

    public function __construct(
        string $stepsPath,
        array $steps = [],
        array $resolved = [],
        string $previewRepo = '',
        string $previewTask = '',
        string $previewFiles = '',
        string $previewStage = 'all',
        public ?string $ref = null,
    ) {
        $last = count($steps) - 1;
        $this->body = [
            new Heading(
                'Customize every step.',
                'Agentic loop customization · shared with molly-run & molly-core',
                "Add, edit, reorder, enable/disable, and scope custom instructions per Install, Project, or Subset (file path glob or task prefix). Saved to {$stepsPath} in the exact JSON array schema read by molly-run and molly-core serve.",
            ),
            new Plate('Add custom step', new LoopStepForm(step: ['order' => (count($steps) + 1) * 10]), new Line(count($steps).' configured', 'MUTED')),
            new Plate('Configured steps', $steps === []
                ? new Line('No custom steps configured yet. Add one above to customize the agentic loop.', 'MUTED')
                : array_map(fn (array $step, int $index) => new LoopStep($step, $index === 0, $index === $last), $steps, array_keys($steps)), new Line('Ordered by execution priority', 'MUTED')),
            new Plate('Effective resolution preview', [
                new Field('Project / repo', Press::set('preview_repo'), $previewRepo),
                new Field('Task ID', Press::set('preview_task'), $previewTask, placeholder: 'ABC-12'),
                new Field('Target files (comma-separated)', Press::set('preview_files'), $previewFiles, placeholder: 'crates/molly-core/src/dashboard.rs'),
                new Choice('Attempt stage', array_values(self::STAGES), Press::set('preview_stage'), self::STAGES[$previewStage] ?? self::STAGES['all']),
                new Button('Preview effective steps', Press::call('index')),
                $resolved === []
                    ? new Line('No enabled steps match this target.', 'MUTED')
                    : new Bullets(array_map(fn (array $step) => [new Line("[{$step['scope_kind']} / {$step['hook']}] {$step['name']}", 'STRONG'), new Written($step['instructions'])], $resolved), true),
            ], new Line(count($resolved).' active for target', 'MUTED')),
        ];
    }
}
