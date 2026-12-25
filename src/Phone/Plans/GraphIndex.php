<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class GraphIndex
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.graph-index';

    public array $body;

    public function __construct(string $workspace, public ?string $ref = null)
    {
        $this->body = [new Fold('Populate Three-Graph Knowledge Store', [
            new Field('Workspace directory', Press::set('workspace'), $workspace),
            new Field('Workspace ID', Press::set('workspace_id'), 'molly'),
            new Field('Composer package', Press::set('package_name'), hint: 'Optional, auto from composer.lock', placeholder: 'e.g. laravel/framework'),
            new Field('Framework docs directory', Press::set('docs_dir'), hint: 'Optional, defaults to workspace docs/', placeholder: rtrim($workspace, '/').'/docs'),
            new Button('Index Application Code', Press::call('kind', 'application')),
            new Button('Index Framework Docs', Press::call('kind', 'framework-docs')),
            new Button('Index Work / Runs Graph', Press::call('kind', 'work')),
            new Line('Each button writes that graph into the shared SQLite knowledge store shown in the coverage cards below, using the same indexing as the Rust dashboard.', 'SMALL'),
        ], true)];
    }
}
