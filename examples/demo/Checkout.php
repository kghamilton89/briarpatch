<?php
function checkout($cart, $region, $express, $customer, $currency, $coupon)
{
    $fee = shippingFee($cart, $region, $express);
    return $cart->total($customer, $currency, $coupon, $fee);
}

function legacyDiscount($price)
{
    return $price * 0.9;
}
