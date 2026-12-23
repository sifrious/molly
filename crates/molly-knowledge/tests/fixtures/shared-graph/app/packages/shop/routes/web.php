<?php

use Illuminate\Support\Facades\Route;

Route::get('/reports', \App\Livewire\OrderPage::class);
Route::get(config('shop.path'), [\App\Http\Controllers\OrderController::class, 'store']);
Route::get('/status', function () {
    return app(\App\Services\OrderReport::class)->label();
});
