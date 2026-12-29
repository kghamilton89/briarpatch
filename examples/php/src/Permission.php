<?php
function canPublish(bool $verified, bool $blocked): bool
{
    if (!$verified) {       // +1
        return false;
    }
    if ($blocked) {         // +1
        return false;
    }
    return true;
}
