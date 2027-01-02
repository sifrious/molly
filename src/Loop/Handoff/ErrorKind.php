<?php

namespace Sifrious\Molly\Loop\Handoff;

/**
 * What is wrong with one field of a refused step document.
 *
 * Mirrors `ErrorKind` in `crates/molly-loop/src/handoff/check.rs`.
 */
enum ErrorKind: string
{
    /** The object has no field with this name. */
    case UnknownField = 'unknown_field';

    /** The value has another JSON type, such as `null` where text is needed. */
    case InvalidType = 'invalid_type';

    /** A field without a default is not there. */
    case MissingField = 'missing_field';

    /** The text is not a value of the enum, or not a kind of the tagged object. */
    case InvalidVariant = 'invalid_variant';

    /** The document has a `schema_version` that this build does not read. */
    case UnsupportedVersion = 'unsupported_version';

    /** The type and shape are right and the value is not, such as a number out of range. */
    case InvalidValue = 'invalid_value';
}
