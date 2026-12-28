<?php

it('shows a product that is there', function () {
    $this->getJson('/stock/lamp')->assertOk()->assertExactJson(['product' => 'lamp', 'count' => 4]);
});

it('shows a product that is sold out', function () {
    $this->getJson('/stock/chair')->assertOk()->assertExactJson(['product' => 'chair', 'count' => 0]);
});

it('does not know another product', function () {
    $this->getJson('/stock/piano')->assertNotFound();
});
