<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\Base\Code;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class SourceExcerpt
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.source-excerpt';

    public array $body;

    public function __construct(
        string $id,
        string $title,
        string $url,
        string $revision,
        string $content,
        bool $folded = false,
        public ?string $ref = null,
    ) {
        $link = new Line('Read the source', 'LINK', Press::open($url));
        $facts = new Facts(['Source ID' => $id, 'Revision' => $revision]);
        $this->body = $folded
            ? [new Fold($title, [$link, $facts, new Code($content)])]
            : [new Line($title, 'SUBHEADING'), $link, $facts, new Fold('Read the bundled excerpt', new Code($content))];
    }
}
