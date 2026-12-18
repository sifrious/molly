<?php

namespace Sifrious\Molly;

use RuntimeException;

/** The task's status does not allow the transition, or another worker claimed or recovered the task first. */
class TaskTransitionIllegal extends RuntimeException {}
