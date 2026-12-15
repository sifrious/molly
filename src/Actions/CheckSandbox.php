<?php

namespace Sifrious\Molly\Actions;

use RuntimeException;
use Sifrious\Molly\Execution\Isolation;
use Sifrious\Molly\Execution\Sandbox;

/** The Sandbox check of molly:doctor. */
class CheckSandbox
{
    public function __construct(private Sandbox $sandbox) {}

    /**
     * Checks whether the writer and Pest can run isolated: Landlock on this host,
     * an unsafe override, or a Linux container of the sandbox image. With an
     * image, a trial container starts only with $startContainer and a workspace.
     *
     * @return array{passed: ?bool, code: string, message: string}
     */
    public function handle(string|false $workspace, bool $startContainer): array
    {
        try {
            $isolation = $this->sandbox->isolation();
        } catch (RuntimeException) {
            return ['passed' => false, 'code' => 'sandbox_unavailable', 'message' => 'This host cannot supply a writer and verifier sandbox. molly:doctor refuses the safe workflow until Landlock and user/network namespaces are available, you name a Docker image in MOLLY_SANDBOX_CONTAINER, or you explicitly set molly.sandbox.allow_unsafe.'];
        }

        if ($isolation === Isolation::Landlock) {
            return ['passed' => true, 'code' => 'sandbox_available', 'message' => 'This host isolates writer and verifier processes with Landlock and a network namespace.'];
        }

        if ($isolation === Isolation::None) {
            return ['passed' => true, 'code' => 'sandbox_unsafe_override', 'message' => 'This host cannot isolate writer and verifier processes. molly.sandbox.allow_unsafe is enabled for local diagnostics only.'];
        }

        $image = $this->sandbox->image();
        $shouldStart = $startContainer && $workspace !== false;
        $problem = $this->sandbox->containerProblem($workspace !== false ? $workspace : '', $shouldStart);

        if ($problem !== null) {
            $colon = strpos($problem, ':');
            $code = $colon === false ? strtolower($problem) : strtolower(substr($problem, 0, $colon));

            return ['passed' => false, 'code' => $code, 'message' => $problem];
        }

        if ($shouldStart) {
            return ['passed' => true, 'code' => 'sandbox_container', 'message' => 'The writer and Pest run in a Linux container of the image '.$image.', with Landlock inside. A trial container ran in it.'];
        }

        return ['passed' => null, 'code' => 'sandbox_container_not_started', 'message' => 'Docker has the image '.$image.'. Molly started no trial container here; run php artisan molly:doctor in the workspace to start one.'];
    }
}
