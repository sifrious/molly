<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Links
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.links';

    public Bullets $list;

    public function __construct(
        array $links,
        public ?string $ref = null,
    ) {
        $this->list = new Bullets(array_map(fn (array $link) => new Line($link['label'], 'LINK', Press::open($link['href'])), $links));
    }
}
