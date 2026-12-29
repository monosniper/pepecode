<?php

namespace App\Services;

use App\Models\Coupon;
use App\Models\Order;
use Illuminate\Support\Facades\DB;

final class OrderService
{
    private const int FREE_DELIVERY_FROM = 5000;

    public function __construct(
        private readonly DiscountCalculator $discountCalculator,
    ) {}

    /** Оформляет заказ: считает скидку и доставку, гасит купон. */
    public function place(Order $order, ?Coupon $coupon = null): Order
    {
        return DB::transaction(function () use ($order, $coupon) {
            $order->discount_amount = $this->discountCalculator->calculate($order, $coupon);
            $order->delivery_cost = $this->deliveryCost($order);
            $order->status = 'placed';
            $order->save();
            $coupon?->increment('used_count');

            return $order;
        });
    }

    /** Стоимость доставки: дорогой заказ везут даром. */
    private function deliveryCost(Order $order): int
    {
        $total = $order->subtotal() - $order->discount_amount;

        return match (true) {
            $total >= self::FREE_DELIVERY_FROM => 0,
            $order->is_express => 900,
            default => 350,
        };
    }
}
