<div>
    <x-status :order="$order" />
    @can('create', App\Models\Order::class)
        <button wire:click="cancel" data-testid="cancel-order">Cancel order</button>
    @endcan
</div>
