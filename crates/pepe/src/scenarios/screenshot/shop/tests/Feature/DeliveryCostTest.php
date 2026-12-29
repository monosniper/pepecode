<?php

namespace Tests\Feature;

use App\Models\Order;
use App\Services\OrderService;
use Tests\TestCase;

final class DeliveryCostTest extends TestCase
{
    public function test_express_delivery_costs_more(): void
    {
        $order = Order::create(['is_express' => true]);
        $order->items()->create(['price' => 700, 'quantity' => 2]);

        app(OrderService::class)->place($order);

        $this->assertSame(900, $order->delivery_cost);
    }
}
