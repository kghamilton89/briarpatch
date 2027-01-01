<?php
function shippingFee($cart, $region, $express)
{
    if ($cart->ready) {
        if ($region === 'local') {
            if ($express) {
                return 10;
            }
            return 5;
        }
    }
    return null;
}
