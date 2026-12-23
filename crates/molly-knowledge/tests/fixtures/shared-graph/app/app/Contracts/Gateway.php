<?php

namespace App\Contracts;

interface Gateway
{
    public function charge(int $amount): void;
}
