# Compatibility

What the application needs to install Molly, and what the release candidate tests verified.

## The application

| Requirement | Declared requirement |
| --- | --- |
| PHP | Composer requires `^8.3`. PHP 8.3 was not tested in RC19. |
| Laravel | Composer allows Laravel 12 and 13. The release evidence below distinguishes installing the package from passing its suite. |
| PHP extensions | DOM, PDO, PDO SQLite |
| Database | Any working Laravel connection |
| Git | Required. The application must be in a Git repository with at least one commit, either at the repository root or in a subdirectory. Molly records the revision each run started from and never runs `git init` or commits for you. |
| Pest | Pest 4 with `pest-plugin-laravel` 4 is tested. Pest 5 is accepted by doctor but not yet part of release testing. |
| Paths | The application, workspace, and `MOLLY_HOME` paths may contain spaces, quotes, and non-ASCII characters. |

## RC19 release evidence

These checks ran manually on macOS 27.0.1 (Apple silicon) for candidate 0.2.0-RC19 (`c520f649`), not in GitHub Actions.

| Check | Observed result |
| --- | --- |
| Package suite (M10.1) | One of ten macOS lanes passed: PHP 8.4.23 with the locked dependencies. PHP 8.5.12 and Laravel 12 package-suite lanes did not pass; the lowest and highest dependency sets are not verified by this run. |
| Fresh application install (M10.2) | Laravel 12.77.0 and 13.46.0 applications on PHP 8.4.23 and 8.5.12 passed the recorded install check (16/16). These checks do not prove the package suite passes in those combinations. No model was run. |
| Sandbox | The seven host sandbox tests skipped on macOS; 12 container tests passed with a local image. Native Linux lanes were not run for RC19. |

PHP versions newer than 8.5 and other platforms are not verified by this record. See [M01.6: release claims versus test evidence](https://linear.app/sifirous/issue/MME-6256/m016-no-untested-platform-is-advertised-as-verified).

## Installing Pest 4

```bash
composer remove --dev phpunit/phpunit --no-update
composer require --dev pestphp/pest:^4.7 pestphp/pest-plugin-laravel:^4.1 -W
./vendor/bin/pest --init
```

New Laravel 12 and 13 applications list `phpunit/phpunit` (12 pins PHPUnit 11, and Pest 4 needs PHPUnit 12), so the first line removes it without resolving, and `-W` lets the second line resolve Pest and PHPUnit together. These applications already allow the `pestphp/pest-plugin` Composer plugin; an older application may need `composer config allow-plugins.pestphp/pest-plugin true` first. `./vendor/bin/pest --init` writes `tests/Pest.php`.

The version-specific RC19 fresh-install results are recorded above.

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
