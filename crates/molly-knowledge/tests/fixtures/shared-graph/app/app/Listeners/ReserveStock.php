<?php

namespace App\Listeners;

use App\Events\OrderPlaced;

class ReserveStock
{
    public function handle(OrderPlaced $event): void {}
}
