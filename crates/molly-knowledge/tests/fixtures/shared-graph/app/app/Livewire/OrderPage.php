<?php

namespace App\Livewire;

use App\Actions\CancelOrder;
use App\Models\Order;
use Livewire\Component;

class OrderPage extends Component
{
    public Order $order;

    public function cancel(CancelOrder $cancel): void
    {
        $cancel->handle($this->order);
    }

    public function render()
    {
        return view('livewire.order-page');
    }
}
