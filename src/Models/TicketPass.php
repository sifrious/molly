<?php

namespace Sifrious\Molly\Models;

use Illuminate\Database\Eloquent\Model;

class TicketPass extends Model
{
    public const PENDING = 'pending';

    public const SENT = 'sent';

    public const REFUSED = 'refused';

    protected $table = 'molly_ticket_passes';

    public $timestamps = false;

    protected $fillable = ['event_id', 'state', 'attempted_at', 'answer'];

    protected function casts(): array
    {
        return ['attempted_at' => 'datetime'];
    }
}
