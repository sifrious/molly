<?php

namespace Sifrious\Molly\Loop\Handoff;

use Attribute;

/**
 * A nullable property that toArray() leaves out when it is null, as the Rust field with
 * `skip_serializing_if = "Option::is_none"` does.
 */
#[Attribute(Attribute::TARGET_PARAMETER | Attribute::TARGET_PROPERTY)]
final readonly class OmitWhenNull {}
