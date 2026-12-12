<?php

use Illuminate\Support\Facades\Route;
use Sifrious\Molly\Http\ChangeImpactController;
use Sifrious\Molly\Http\HandleInertiaRequests;
use Sifrious\Molly\Http\LearningPathController;
use Sifrious\Molly\Http\LocalUi;
use Sifrious\Molly\Http\PlanController;
use Sifrious\Molly\Http\ProjectGraphController;
use Sifrious\Molly\Http\ReadinessController;
use Sifrious\Molly\Http\RunController;
use Sifrious\Molly\Http\StatusController;
use Sifrious\Molly\Http\TaskAdviceController;
use Sifrious\Molly\Http\TaskConnectionController;
use Sifrious\Molly\Http\TaskController;
use Sifrious\Molly\Http\TicketController;
use Sifrious\Molly\Http\UiAssetController;

Route::middleware(['web', LocalUi::class])->prefix(config('molly.ui.prefix', 'molly'))->name('molly.')->group(function (): void {
    Route::get('/', [TaskController::class, 'index'])->name('tasks.index');
    Route::get('/readiness', [ReadinessController::class, 'show'])->name('readiness');
    Route::get('/status/bar', [StatusController::class, 'bar'])->name('status.bar');
    Route::get('/graph', [ProjectGraphController::class, 'show'])->name('graph');
    Route::get('/change-impact', [ChangeImpactController::class, 'show'])->name('change-impact');
    Route::get('/learn', [LearningPathController::class, 'index'])->name('learning-paths.index');
    Route::get('/learn/{templateId}', [LearningPathController::class, 'show'])->name('learning-paths.show');
    Route::get('/guide', [PlanController::class, 'guide'])->name('guide');
    Route::get('/plans', [PlanController::class, 'index'])->name('plans.index');
    Route::post('/plans/{plan}/suggest', [PlanController::class, 'suggest'])->name('plans.suggest');
    Route::get('/plans/create', [PlanController::class, 'create'])->name('plans.create');
    Route::post('/plans', [PlanController::class, 'store'])->name('plans.store');
    Route::get('/plans/{plan}', [PlanController::class, 'show'])->name('plans.show');
    Route::post('/plans/{plan}/answers', [PlanController::class, 'answer'])->name('plans.answers');
    Route::post('/plans/{plan}/tasks', [PlanController::class, 'task'])->name('plans.tasks');
    Route::get('/tasks/create', [TaskController::class, 'create'])->name('tasks.create');
    Route::post('/tasks', [TaskController::class, 'store'])->name('tasks.store');
    Route::get('/tasks/{task}', [TaskController::class, 'show'])->name('tasks.show');
    Route::get('/tasks/{task}/connections', [TaskConnectionController::class, 'show'])->name('tasks.connections');
    Route::post('/tasks/{task}/connections', [TaskConnectionController::class, 'link'])->name('tasks.connections.link');
    Route::post('/tasks/{task}/connections/refresh', [TaskConnectionController::class, 'refresh'])->name('tasks.connections.refresh');
    Route::post('/tasks/{task}/advice', [TaskAdviceController::class, 'show'])->name('tasks.advice');
    Route::post('/tasks/{task}/name', [TaskController::class, 'name'])->name('tasks.name');
    Route::post('/tasks/{task}/start', [TaskController::class, 'start'])->name('tasks.start');
    Route::post('/tasks/{task}/retry', [TaskController::class, 'retry'])->name('tasks.retry');
    Route::post('/tasks/{task}/stop', [TaskController::class, 'stop'])->name('tasks.stop');
    Route::get('/runs/{run}', [RunController::class, 'show'])->name('runs.show');
    Route::get('/assets/{path}', [UiAssetController::class, 'show'])->where('path', '.*')->name('assets');
    Route::middleware(HandleInertiaRequests::class)->group(function (): void {
        Route::get('/status', [StatusController::class, 'show'])->name('status');
        Route::get('/tickets', [TicketController::class, 'index'])->name('tickets.index');
        Route::get('/tickets/upcoming', [TicketController::class, 'upcoming'])->name('tickets.upcoming');
        Route::get('/tickets/milestones', [TicketController::class, 'milestones'])->name('tickets.milestones');
        Route::get('/tickets/{key}', [TicketController::class, 'show'])->where('key', '[A-Z][A-Z0-9]*-[0-9]+')->name('tickets.show');
    });
});
