<?php

use App\Events\OrderPlaced;
use App\Models\Order;
use App\Models\User;
use Illuminate\Support\Facades\Event;

it('places an order', function () {
    Event::fake();
    $user = User::factory()->create();
    $this->actingAs($user)->post(route('orders.store'), ['total' => 100])->assertRedirect();
    Event::assertDispatched(OrderPlaced::class);
    expect(Order::count())->toBe(1);
});
