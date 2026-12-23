<?php

namespace App\Console\Commands;

use App\Actions\CancelOrder;
use App\Models\Order;
use Illuminate\Console\Command;

class ExpireOrders extends Command
{
    protected $signature = 'orders:expire';

    public function handle(CancelOrder $cancel): void
    {
        Order::where('status', 'pending')->each(fn (Order $order) => $cancel->handle($order));
    }
}
