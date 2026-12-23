<?php

namespace Database\Seeders;

use App\Models\User;
use Illuminate\Database\Seeder;

class MemberSeeder extends Seeder
{
    public function run(): void
    {
        User::factory()->create(['email' => 'member@example.test', 'role' => 'member']);
        User::factory()->create(['email' => 'expired@example.test', 'role' => 'expired']);
    }
}
