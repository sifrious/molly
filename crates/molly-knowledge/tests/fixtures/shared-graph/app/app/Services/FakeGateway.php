<?php

namespace App\Services;

use App\Contracts\Gateway;

class FakeGateway implements Gateway
{
    public function charge(int $total): void {}
}
