```php
<?php
public function amount(Order $order, ?Coupon $coupon): int
```

Считает скидку на заказ, истёкший купон её не даёт.

**$order** `Order` заказ с загруженными позициями

**$coupon** `Coupon|null` купон покупателя, если он есть

**Возвращает** `int` сумма скидки в рублях
