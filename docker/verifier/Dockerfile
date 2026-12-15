# The image in which Molly runs the writer and Pest on a host without Landlock, such as a Mac.
# Molly never pulls or builds it. Build it with the PHP version of the application:
#
#   docker build --build-arg PHP=8.4 --tag molly-verifier vendor/sifrious/molly/docker/verifier
#
# Then name it in .env: MOLLY_SANDBOX_CONTAINER=molly-verifier
#
# The image has to be Debian-based: Molly's Landlock code calls the C library as libc.so.6.
ARG PHP=8.4
FROM php:${PHP}-cli

# FFI lets run-sandboxed.php restrict the process with Landlock. The other extensions a fresh
# Laravel application and Pest need are part of the official image.
RUN apt-get update \
    && apt-get install --yes --no-install-recommends libffi-dev \
    && docker-php-ext-install ffi pcntl \
    && rm -rf /var/lib/apt/lists/*
