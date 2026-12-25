<?php

namespace Sifrious\Molly\Phone\Runs;

use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\ViewData;

final readonly class ChangeImpactPage
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.change-impact-page';

    public Stack $content;

    /** @param  array<string, mixed>  $delta  what GraphDeltaView::toArray() returns */
    public function __construct(array $delta, string $section = 'changed_directly', ?string $selected = null)
    {
        $this->content = new Stack([
            new Heading('Change impact', lede: 'Graph-backed change and impact overlay. Each section groups items by their relationship to the change: direct edits, affected neighbors, test coverage, unproven relationships, and visual changes. Unknown impact stays unknown.'),
            new ChangeImpact($delta, $section, $selected),
        ]);
    }
}
