<?php

namespace App\Http\Controllers;

use Illuminate\Http\JsonResponse;

class StockController
{
    private const STOCK = ['lamp' => 4, 'chair' => 0];

    public function show(string $product): JsonResponse
    {
        $count = self::STOCK[$product] ?? 0;

        return response()->json(['product' => $product, 'count' => $count]);
    }
}
