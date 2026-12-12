<?php

use Sifrious\Molly\Settings\MollyHome;

/** Set or unset environment variables for one test, and put the previous values back afterwards. */
function withHomeEnvironment(array $variables, Closure $test): void
{
    $previous = array_map(getenv(...), array_combine(array_keys($variables), array_keys($variables)));
    $apply = function (array $values): void {
        foreach ($values as $name => $value) {
            putenv($value === false ? $name : $name.'='.$value);
        }
    };
    $apply($variables);
    try {
        $test();
    } finally {
        $apply($previous);
    }
}

it('decides the Molly home from the environment', function (string|false $mollyHome, string|false $home, string|false $userProfile, string $expected) {
    expect(MollyHome::resolve($mollyHome, $home, $userProfile, '/tmp/system'))->toBe($expected);
})->with([
    'MOLLY_HOME is used as it is' => ['/data/molly', '/Users/ada', 'C:\\Users\\ada', '/data/molly'],
    'MOLLY_HOME loses its trailing slashes' => ['/data/molly//', '/Users/ada', false, '/data/molly'],
    'MOLLY_HOME with backslashes' => ['D:\\molly\\', false, false, 'D:/molly'],
    'MOLLY_HOME may be named 0' => ['0', '/Users/ada', false, '0'],
    'an empty MOLLY_HOME counts as unset' => ['', '/Users/ada', false, '/Users/ada/.molly'],
    'HOME' => [false, '/Users/ada/', 'C:\\Users\\ada', '/Users/ada/.molly'],
    'USERPROFILE when HOME is unset' => [false, false, 'C:\\Users\\ada', 'C:/Users/ada/.molly'],
    'USERPROFILE when HOME is empty' => [false, '', 'C:\\Users\\ada', 'C:/Users/ada/.molly'],
    'the temporary directory when neither is set' => [false, false, false, '/tmp/system/.molly'],
    'the temporary directory when both are empty' => [false, '', '', '/tmp/system/.molly'],
]);

it('reads the environment of this process', function () {
    withHomeEnvironment(['MOLLY_HOME' => '/data/molly', 'HOME' => '/Users/ada'], fn () => expect(MollyHome::path())->toBe('/data/molly'));
    withHomeEnvironment(['MOLLY_HOME' => false, 'HOME' => '/Users/ada'], fn () => expect(MollyHome::path())->toBe('/Users/ada/.molly'));
    withHomeEnvironment(['MOLLY_HOME' => false, 'HOME' => false, 'USERPROFILE' => '/profiles/ada'], fn () => expect(MollyHome::path())->toBe('/profiles/ada/.molly'));
    withHomeEnvironment(['MOLLY_HOME' => false, 'HOME' => false, 'USERPROFILE' => false], fn () => expect(MollyHome::path())->toBe(rtrim(str_replace('\\', '/', sys_get_temp_dir()), '/').'/.molly'));
});
