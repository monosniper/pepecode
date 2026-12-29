<?php

namespace App\Http\Controllers;

use App\Models\Coupon;
use App\Models\Order;
use App\Services\OrderService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

final class OrderController
{
    public function place(Request $request, Order $order, OrderService $orders): JsonResponse
    {
        $data = $request->validate(['coupon' => ['nullable', 'string', 'exists:coupons,code']]);
        $coupon = Coupon::query()->firstWhere('code', $data['coupon'] ?? null);

        $orders->place($order, $coupon);

        return response()->json($order);
    }
}
