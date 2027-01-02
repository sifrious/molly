<?php

namespace Sifrious\Molly\Loop\Handoff;

use Attribute;

/**
 * An array property that holds a JSON list, and the type of its items: `string`, `int`, `bool`,
 * a record class, an enum or a tagged-union interface.
 */
#[Attribute(Attribute::TARGET_PARAMETER | Attribute::TARGET_PROPERTY)]
final readonly class ListOf
{
    public function __construct(public string $type) {}
}
