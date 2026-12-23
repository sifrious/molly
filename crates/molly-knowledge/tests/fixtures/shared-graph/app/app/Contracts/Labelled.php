<?php

namespace App\Contracts;

use Countable;
use Stringable;

interface Labelled extends HasLabel, Stringable, Countable {}
