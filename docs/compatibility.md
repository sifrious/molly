# Compatibility

What Molly needs from the application, and which combinations the release tests cover.

## The application

| Requirement | Supported |
| --- | --- |
| PHP | 8.3, 8.4, 8.5 |
| Laravel | 12, 13 |
| PHP extensions | DOM, PDO, PDO SQLite |
| Database | Any working Laravel connection |
| Git | Required. The application must be in a Git repository with at least one commit, either at the repository root or in a subdirectory. Molly records the revision each run started from and never runs `git init` or commits for you. |
| Pest | Pest 4 with `pest-plugin-laravel` 4 is tested. Pest 5 is accepted by doctor but not yet part of release testing. |
| Paths | The application, workspace, and `MOLLY_HOME` paths may contain spaces, quotes, and non-ASCII characters. |

## What the release tests cover

| Check | Coverage |
| --- | --- |
| Package test suite | PHP 8.3, 8.4, and 8.5 on the locked dependencies, plus the lowest and highest dependency sets Composer will resolve |
| Fresh application install | New Laravel 12 and 13 applications: install, publish config, migrate, create and read a task, index Laravel knowledge, confirm `--no-dev` leaves Molly out |
| Jev | The package suite against the accepted Laravel AI classification commit, with the live-capability tests required to run |
| Sandbox | The Landlock sandbox tests run on Linux and skip on macOS. The container tests run where `MOLLY_TEST_SANDBOX_CONTAINER` names a local image, and skip elsewhere |
| Paths with spaces and Unicode | `molly:project-init`, `molly:create`, `molly:start` with the real Pest binary and Clever, `molly:show`, `molly:journal`, `molly:handoff`, `molly:story`, `molly:run`, `molly:worker`, and the Git commands `molly:project-new` prints, in a path such as `/tmp/Molly's Tëst ✓/app`. The model is faked. |

The fresh-application job installs the checked-out package. It does not run a model.

## Installing Pest 4

```bash
composer remove --dev phpunit/phpunit --no-update
composer require --dev pestphp/pest:^4.7 pestphp/pest-plugin-laravel:^4.1 -W
./vendor/bin/pest --init
```

New Laravel 12 and 13 applications list `phpunit/phpunit` (12 pins PHPUnit 11, and Pest 4 needs PHPUnit 12), so the first line removes it without resolving, and `-W` lets the second line resolve Pest and PHPUnit together. These applications already allow the `pestphp/pest-plugin` Composer plugin; an older application may need `composer config allow-plugins.pestphp/pest-plugin true` first. `./vendor/bin/pest --init` writes `tests/Pest.php`.

This sequence was run on fresh Laravel 12.69.2 and 13.33.0 applications with PHP 8.4.23 and Composer 2.10.2. It installed Pest 4.7.8 and PHPUnit 12.5.33, and both example tests passed.

## The sandbox

On Linux, Molly isolates the writer and the Pest process with Landlock and user and network namespaces. macOS cannot, so doctor reports `sandbox_unavailable` there; [Getting started](getting-started.md#macos-and-the-sandbox) explains the Linux container and the override.

The container was measured on macOS with Colima 0.10.3 (Docker Engine 29.5.2, Docker client 29.8.0) and a local arm64 Linux image with PHP, FFI and Landlock ABI 4. Colima shares the home folder and not `/var/folders`. Docker Desktop was not measured. The Dockerfile in `docker/verifier` has not been built yet, so it counts as unproven, also for PHP 8.5 (`--build-arg PHP=8.5`).

To run the container tests, build or choose a local image and point the tests at a folder Docker shares:

```bash
MOLLY_TEST_SANDBOX_CONTAINER=molly-verifier MOLLY_TEST_SANDBOX_ROOT="$HOME/molly-container-tests" vendor/bin/pest tests/Feature/ContainerIsolationTest.php
```

## Next

- [Getting started](getting-started.md)
- [Troubleshooting](troubleshooting.md)
