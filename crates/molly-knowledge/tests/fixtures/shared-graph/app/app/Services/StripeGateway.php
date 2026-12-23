<?php

namespace App\Services;

use App\Contracts\Gateway;

class StripeGateway implements Gateway
{
    public function charge(int $amount): void {}
}
