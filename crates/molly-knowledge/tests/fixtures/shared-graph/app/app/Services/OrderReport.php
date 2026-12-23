<?php

namespace App\Services;

use App\Contracts\Gateway;
use App\Contracts\Labelled;
use App\Models\Order;
use Closure;
use Illuminate\Contracts\Foundation\Application;
use Throwable;

use function App\Support\{money, shorten as short};

class OrderReport implements Labelled
{
    private array $rows = [];

    public function __construct(private Application $app) {}

    public static function list(?Order $order = null, ?Closure $each = null): string
    {
        $each?->__invoke($order);

        return "({$order->label()}) $order->total";
    }

    public function &rows(): array
    {
        return $this->rows;
    }

    public function label(): string
    {
        return static::list().money(1).short('order');
    }

    public function copy(): static
    {
        return app(static::class)->with($this->rows());
    }

    public function register(Order $order): string
    {
        $this->app->bind(Gateway::class, fn () => new StripeGateway($order->label()));
        $this->app->as($order->status);

        try {
            return \Illuminate\Support\Str::of($order->label())->upper()->map->values()->first();
        } catch (Throwable $error) {
            return "Failed: {$error->getMessage()}";
        }
    }

    public function swap(bool $live): void
    {
        $live
            ? $this->app->bind(Gateway::class, StripeGateway::class)
            : $this->app->bind(Gateway::class, FakeGateway::class);
    }

    private function with(array $rows): static
    {
        $this->rows = $rows;

        return $this;
    }
}
