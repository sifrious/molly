<?php

namespace Sifrious\Molly\Loop\Handoff;

use Attribute;

/**
 * An array property that holds a JSON object by name, such as a Rust `BTreeMap`, and the type
 * of its values. toArray() writes an empty map as an object, so it prints as `{}`.
 */
#[Attribute(Attribute::TARGET_PARAMETER | Attribute::TARGET_PROPERTY)]
final readonly class MapOf
{
    public function __construct(public string $type) {}
}
