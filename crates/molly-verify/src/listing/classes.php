<?php

// Pest or PHPUnit loads this file first, when the verifier asks it for the list of its tests.
// At its end it writes down which classes below TestCase it has loaded, into a file next to
// this one. What follows from that is decided in classes.php.

register_shutdown_function(function () {
    $classes = [];

    foreach (get_declared_classes() as $name) {
        if (! is_subclass_of($name, 'PHPUnit\Framework\TestCase')) {
            continue;
        }

        $class = new ReflectionClass($name);

        if ($class->isAbstract()) {
            continue;
        }

        $file = $class->getFileName();
        $listed = [
            'class' => strtok($class->name, "\0"), // a class without a name has a zero byte and the place after it
            'file' => $class->getStaticPropertyValue('__filename', $file), // Pest keeps the test file in $__filename
            'tests' => false,
        ];

        foreach ($class->getMethods(ReflectionMethod::IS_PUBLIC) as $method) {
            if (str_starts_with($method->name, 'test') || $method->getAttributes('PHPUnit\Framework\Attributes\Test')) {
                $listed['tests'] = true;
                break;
            }
        }

        $classes[] = $listed;
    }

    file_put_contents(__FILE__.'.json', json_encode($classes, JSON_INVALID_UTF8_SUBSTITUTE));
});
