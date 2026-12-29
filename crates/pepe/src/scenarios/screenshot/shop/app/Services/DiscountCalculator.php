<?php

namespace App\Services;

use App\Models\Coupon;
use App\Models\Order;

final class DiscountCalculator
{
    private const int MAX_PERCENT = 30;

    /**
     * Считает скидку на заказ в рублях.
     *
     * Процент купона не больше предельного, а истёкший купон
     * скидки не даёт.
     *
     * @param Order $order заказ с загруженными позициями
     * @param Coupon|null $coupon купон покупателя, если он есть
     * @return int сумма скидки
     */
    public function calculate(Order $order, ?Coupon $coupon): int
    {
        if ($coupon === null || $coupon->isExpired()) {
            return 0;
        }

        $percent = min($coupon->percent, self::MAX_PERCENT);

        return intdiv($order->subtotal() * $percent, 100);
    }
}
