<?php

use App\Http\Controllers\OrderController;
use App\Livewire\OrderPage;
use Illuminate\Support\Facades\Route;

Route::middleware(['auth', 'member'])->group(function () {
    Route::post('/orders', [OrderController::class, 'store'])->name('orders.store');
    Route::get('/orders/{order}', OrderPage::class)->name('orders.show');
});
