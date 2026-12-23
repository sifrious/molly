<?php

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;

class EnsureMember
{
    public function handle(Request $request, Closure $next)
    {
        abort_unless($request->user()->role === 'member', 403);

        return $next($request);
    }
}
