<?php

namespace App\Actions;

use App\Contracts\Gateway;
use App\Enums\OrderStatus;
use App\Events\OrderPlaced;
use App\Jobs\SendReceipt;
use App\Models\Order;

class PlaceOrder
{
    public function __construct(private Gateway $gateway, private Notifier $notifier) {}

    public function handle($user, array $data): Order
    {
        $this->gateway->charge($data['total']);
        $order = Order::create(['user_id' => $user->id, 'total' => $data['total'], 'status' => OrderStatus::Pending]);
        event(new OrderPlaced($order));
        SendReceipt::dispatch($order);
        $this->notifier->tell($order);
        if (config('orders.audit')) {
            $method = 'audit';
            $this->$method($order);
        }

        return $order;
    }

    private function audit(Order $order): void {}
}
