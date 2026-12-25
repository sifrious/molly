//! Prints the tokens of each PHP file named on the command line, one per line as
//! `<line> <name> <json text>`, so it can be diffed with PHP's own tokens:
//!
//! ```text
//! php -r 'foreach (PhpToken::tokenize(file_get_contents($argv[1]), TOKEN_PARSE) as $t)
//!     echo $t->line, " ", $t->getTokenName(), " ",
//!     json_encode($t->text, JSON_UNESCAPED_SLASHES|JSON_UNESCAPED_UNICODE|JSON_INVALID_UTF8_SUBSTITUTE), "\n";' file.php
//! ```

use molly_complexity::structure::{lexer, php_encode};

fn main() {
    for path in std::env::args().skip(1) {
        let source = std::fs::read(&path).expect("the file is readable");
        for token in lexer::tokenize(&source) {
            let text = String::from_utf8_lossy(token.text(&source)).into_owned();
            println!(
                "{} {} {}",
                token.line,
                token.kind.name(),
                php_encode(&serde_json::Value::String(text), false)
            );
        }
    }
}
