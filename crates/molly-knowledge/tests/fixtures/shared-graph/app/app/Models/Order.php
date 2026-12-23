<?php

namespace App\Models;

use App\Enums\OrderStatus;
use Illuminate\Database\Eloquent\Model;

class Order extends Model
{
    protected $fillable = ['user_id', 'total', 'status'];

    protected $casts = ['status' => OrderStatus::class];

    public function user()
    {
        return $this->belongsTo(User::class);
    }

    public static function close(int $id): void
    {
        static::where('id', $id)->update(['status' => 'closed', 'total' => 0]);
    }

    public function label(): string
    {
        return "#{$this->id}";
    }
}
