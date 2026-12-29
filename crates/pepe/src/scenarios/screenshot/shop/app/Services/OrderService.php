<?php

namespace App\Services;

use App\Models\Coupon;
use App\Models\Order;

final class OrderService
{
    private const int FREE_DELIVERY = 5000;

    public function __construct(
        private readonly DiscountCalculator $discounts,
    ) {}

    /** Оформляет заказ: скидка, доставка, купон. */
    public function place(Order $order, ?Coupon $coupon): void
    {
        $order->discount = $this->quote($order, $coupon);
        $order->delivery_cost = match (true) {
            $order->subtotal() >= self::FREE_DELIVERY => 0,
            $order->is_express => 900,
            default => 350,
        };
        $order->status = 'placed';
        $order->save();
        $coupon?->increment('uses');
    }

    /** Скидка до оформления: её показывает корзина. */
    public function quote(Order $order, ?Coupon $coupon): int
    {
        return $this->discounts->amount($order, $coupon);
    }
}
