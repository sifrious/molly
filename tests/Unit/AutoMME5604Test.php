<?php

use Sifrious\Molly\Actions\EvaluateWithTypeSafe;
use Sifrious\Molly\Actions\SuggestPlanReview;
use Sifrious\Molly\PlanningGuide;

test('exposes one application-level Jev availability method', function () {
    $evaluate = new class extends EvaluateWithTypeSafe
    {
        public function __construct() {}
    };
    $guide = new class extends PlanningGuide
    {
        public function __construct() {}
    };
    $action = new SuggestPlanReview($evaluate, $guide);
    expect(method_exists($action, 'jevAvailable'))->toBeTrue();
});
