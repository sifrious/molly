<?php

namespace Sifrious\Molly\Execution;

/** What holds back the code that a run starts: the writer of the proposal and Pest. */
enum Isolation: string
{
    case Landlock = 'landlock';
    case Container = 'container';
    case None = 'none';
}
