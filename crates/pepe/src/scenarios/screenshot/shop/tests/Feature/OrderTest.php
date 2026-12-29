<?php

namespace Tests\Feature;

use App\Models\Coupon;
use App\Models\Order;
use App\Services\OrderService;
use Tests\TestCase;

final class OrderTest extends TestCase
{
    /** Срочную доставку купон не удешевляет. */
    public function test_express_costs_more(): void
    {
        $order = Order::create(['is_express' => true]);
        $order->items()->create(['price' => 700]);
        $coupon = Coupon::create([
            'code' => 'SPRING',
            'percent' => 10,
            'expires_at' => now()->addDay(),
        ]);

        $orders = app(OrderService::class);
        $orders->place($order, $coupon);

        $this->assertSame(900, $order->delivery_cost);
    }
}
