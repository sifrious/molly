<?php

namespace Sifrious\Molly\Redaction;

use RuntimeException;

/**
 * The workspace .env could not be read in a way that is proved to find every secret
 * phpdotenv would read, so the redactor fails closed: everything it is given is
 * replaced whole.
 */
final class UnreadableEnvironment extends RuntimeException {}
