<?php

namespace Sifrious\Molly\Http;

use Illuminate\Contracts\View\View;
use Illuminate\Http\Request;
use Sifrious\Molly\Phone\Gallery;

class PhoneComponentController
{
    public function show(Request $request, Gallery $gallery): View
    {
        $groups = $gallery->groups();
        $group = $request->string('group')->value();
        $rows = $gallery->rows(isset($groups[$group]) ? $group : array_key_first($groups));

        return view('molly::phone-components', [
            'groups' => $groups,
            'group' => isset($groups[$group]) ? $group : array_key_first($groups),
            'counts' => $gallery->counts(),
            'rows' => $rows,
            'shown' => $gallery->component($rows[$request->string('component')->value()] ?? $rows[array_key_first($rows)]),
            'dark' => $request->boolean('dark'),
        ]);
    }
}
