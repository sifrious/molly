<?php

namespace App\Actions;

use App\Models\Order;

class CancelOrder
{
    public function handle(Order $order): void
    {
        $order->update(['status' => 'cancelled']);
    }
}
