<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/**
 * @property int $discount_amount
 * @property int $delivery_cost
 * @property bool $is_express
 * @property string $status
 */
class Order extends Model
{
    protected $guarded = [];

    protected $casts = ['is_express' => 'bool'];

    public function items(): HasMany
    {
        return $this->hasMany(OrderItem::class);
    }

    /** Сумма позиций в рублях без скидки и доставки. */
    public function subtotal(): int
    {
        return $this->items->sum(fn (OrderItem $item) => $item->price * $item->quantity);
    }
}
