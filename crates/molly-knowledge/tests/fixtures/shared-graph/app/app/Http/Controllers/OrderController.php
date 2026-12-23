<?php

namespace App\Http\Controllers;

use App\Actions\PlaceOrder;
use App\Http\Requests\StoreOrderRequest;

class OrderController
{
    public function __construct(private PlaceOrder $place) {}

    public function store(StoreOrderRequest $request)
    {
        $order = $this->place->handle($request->user(), $request->validated());

        return redirect()->route('orders.show', $order);
    }
}
