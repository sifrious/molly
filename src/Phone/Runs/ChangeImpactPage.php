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
            new Heading('Change impact'),
            new ChangeImpact($delta, $section, $selected),
        ]);
    }
}
