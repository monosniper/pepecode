<?php

use App\Http\Controllers\OrderController;
use Illuminate\Support\Facades\Route;

Route::post('/orders/{order}/place', [OrderController::class, 'place'])
    ->middleware('auth:sanctum');
