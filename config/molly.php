<?php

use Illuminate\Support\Env;

return [
    /*
     | The agent, the model, the two time limits in seconds, and the attempt
     | limit. A value set here or in MOLLY_AGENT or MOLLY_LOCAL_MODEL applies to
     | this application only and wins over the settings of the machine, which
     | Bloom and molly:settings-set save. Null uses the machine's setting, and
     | without one: ollama, no model, 180, 120 and 3. See docs/settings.md.
     */
    'agent' => env('MOLLY_AGENT'),
    'model' => env('MOLLY_LOCAL_MODEL'),
    /*
     | The Prism provider Molly calls by default: ollama unless MOLLY_PROVIDER names
     | another Prism provider, such as anthropic or gemini. A step, group or workflow
     | can choose its own provider and model, which wins over this default.
     | See docs/reference/configuration.md.
     */
    'provider' => env('MOLLY_PROVIDER', 'ollama'),
    /*
     | The providers Molly may contact, as a comma-separated list of claude-code,
     | anthropic, gemini, ollama, amp and typesafe. claude means claude-code and anthropic, and
     | all means every one. Null or empty sets no limit. Molly refuses any
     | other provider with PROVIDER_NOT_ALLOWED before it contacts it, and
     | refuses every provider while the list is invalid. See docs/providers.md.
     */
    // Read as written: env() would turn the text null or empty into no list.
    'providers' => Env::getRepository()->get('MOLLY_PROVIDERS'),
    'timeout' => null,
    /*
     | Before Ollama loads a model it does not already hold, Molly refuses with
     | MODEL_MEMORY_INSUFFICIENT when the model's size plus this headroom, in
     | gigabytes of 10^9 bytes, is more than the available memory that
     | molly:preflight measures. Unknown memory never causes a refusal.
     */
    'memory' => [
        'headroom_gb' => 11,
    ],
    'test_timeout' => null,
    'max_files' => 8,
    'max_file_bytes' => 65536,
    'max_attempts' => null,
    'repair' => [
        'per_failure' => 3,
    ],

    'agent_bus' => [
        'lease_seconds' => 120,
        'worker_id' => null,
    ],
    /*
     | molly:worker runs `php artisan queue:work` with this binary.
     | Null uses the PHP binary running the Artisan command.
     */
    'worker' => [
        'php_binary' => env('MOLLY_WORKER_PHP_BINARY'),
    ],
    'parallel_checks' => true,
    'verification' => [
        'pest' => 'required',
        'tarpit' => 'required',
        'parallel_join' => 'required',
        'false_green' => 'required',
    ],
    'verification_actions' => [
        'pest' => 'retry',
        'tarpit' => 'retry',
        'parallel_join' => 'retry',
        'false_green' => 'fail',
    ],
    /*
     | The mutation probe is off by default. While it is off, every run records
     | false_green as NOT_RUN and advisory. verification.false_green applies
     | once the probe is on.
     */
    'false_green' => [
        'enabled' => env('MOLLY_FALSE_GREEN', false),
        'max_mutations' => 2,
        'timeout_seconds' => 30,
    ],
    /*
     | container names a Docker image, for example molly-verifier:local. The
     | writer and Pest then run in a Linux container of it, with Landlock
     | inside, also on a Mac, and it wins over allow_unsafe. Molly never pulls
     | or builds the image: build it from docker/verifier/Dockerfile. Null
     | runs them on this computer: in Landlock on Linux, else only with
     | allow_unsafe.
     */
    'sandbox' => [
        'allow_unsafe' => env('MOLLY_SANDBOX_ALLOW_UNSAFE', false),
        'container' => env('MOLLY_SANDBOX_CONTAINER'),
    ],
    'knowledge' => [
        'database' => env('MOLLY_KNOWLEDGE_DATABASE', '.molly/knowledge.sqlite'),
    ],
    /*
     | Tuitor keeps each pack version a learner starts in <TUITOR_HOME>/packs/<pack_id>/<version>/,
     | and TUITOR_HOME defaults to ~/.tuitor. molly:lesson reads that folder to check the lessons it
     | names. Molly lists version folders and hashes files there; it never decodes a pack file.
     */
    'tuitor' => [
        // ?: so an empty value counts as unset, as Tuitor itself reads TUITOR_HOME.
        'packs' => env('MOLLY_TUITOR_PACKS') ?: (env('TUITOR_HOME') ?: rtrim((string) env('HOME'), '/').'/.tuitor').'/packs',
    ],
    'preview' => [
        'command' => env('MOLLY_PREVIEW_COMMAND'),
        'url' => env('MOLLY_PREVIEW_URL'),
        'viewport' => env('MOLLY_PREVIEW_VIEWPORT', '1280x720'),
    ],
    /*
     | Jev gate (MME-5547): single enabling point MOLLY_JEV_ENABLED.
     | Non-true values are disabled. Credentials / base URL come from
     | ai.providers.typesafe (TYPESAFE_API_KEY) — not from this file.
     */
    'jev' => [
        'enabled' => filter_var(env('MOLLY_JEV_ENABLED', false), FILTER_VALIDATE_BOOLEAN),
        'model' => 'jev-latest',
        'confidence_threshold' => 0.8,
        'timeout' => 30,
        'instructions' => 'Which next action does this task and its test and review evidence support?',
    ],
    /*
     | The optional Rust core. Null keeps every capability in PHP. Set MOLLY_RUST_CORE to the
     | molly-core binary (cargo install --path crates/molly-core) to let Molly ask it first.
     | A missing, old, slow or failing binary falls back to PHP. Timeout is seconds per call.
     */
    'rust_core' => [
        'binary' => env('MOLLY_RUST_CORE'),
        'timeout' => 10,
    ],
    'ui' => [
        'enabled' => env('MOLLY_UI_ENABLED', false),
        'prefix' => 'molly',
    ],
    /*
     | The folder of the molly-gate decisions log the Factory reads, to show an approval a person
     | recorded in a terminal. Null reads ~/.molly/gate of the account, as molly-gate does. No
     | environment variable moves it. The Factory never writes there.
     */
    'gate' => [
        'home' => null,
    ],
    /*
     | Configured model providers allowed by the Ask Model UI endpoints for
     | non-loopback OpenAI-compatible requests. Each key names an allowed
     | environment variable and its configured base URL origin. Loopback
     | endpoints never receive process environment credentials.
     */
    'ask' => [
        'providers' => [
            'OPENAI_API_KEY' => env('OPENAI_BASE_URL', 'https://api.openai.com'),
            'XAI_API_KEY' => env('XAI_BASE_URL', 'https://api.x.ai'),
            'OPENROUTER_API_KEY' => env('OPENROUTER_BASE_URL', 'https://openrouter.ai'),
            'GROQ_API_KEY' => env('GROQ_BASE_URL', 'https://api.groq.com'),
            'TOGETHER_API_KEY' => env('TOGETHER_BASE_URL', 'https://api.together.xyz'),
            'MISTRAL_API_KEY' => env('MISTRAL_BASE_URL', 'https://api.mistral.ai'),
            'ANTHROPIC_API_KEY' => env('ANTHROPIC_BASE_URL', 'https://api.anthropic.com'),
            'GEMINI_API_KEY' => env('GEMINI_BASE_URL', 'https://generativelanguage.googleapis.com'),
            'TYPESAFE_API_KEY' => env('TYPESAFE_BASE_URL'),
            'MOLLY_OPENAI_API_KEY' => env('MOLLY_OPENAI_BASE_URL'),
        ],
    ],
    /*
     | Where molly-core keeps its runs: the --state folder of `molly-core run`, or several separated
     | by commas. A path may start with ~ and contain *. The status bar and the status page read these
     | folders only.
     */
    'runs' => [
        'paths' => env('MOLLY_RUN_PATHS', base_path('.molly/runs')),
    ],
    /*
     | The ticket screens read a Linear snapshot and its curated order, both written by
     | scripts/linear/ticket-graph.php. The upcoming page reads a whole project, written by
     | scripts/linear/project-snapshot.php to MOLLY_HOME/linear/project.json unless "project" names
     | another copy. That file keeps private titles, so keep it out of repositories. Molly reads these files only; Linear stays the source.
     */
    'tickets' => [
        'snapshot' => env('MOLLY_TICKET_SNAPSHOT', base_path('docs/rust/ticket-graph.snapshot.json')),
        'curated' => env('MOLLY_TICKET_CURATED', base_path('scripts/linear/ticket-graph.json')),
        'project' => env('MOLLY_LINEAR_PROJECT'),
        'pull_request_url' => env('MOLLY_TICKET_PULL_REQUEST_URL', 'https://github.com/sifrious/molly/pull/'),
    ],
    /*
     | The command log copies each saved lifecycle event to .molly/commands/, one file per UTC day.
     | "events" lists the event types to copy, and ['*'] copies every one. Files older than
     | "retention_days" are deleted; null keeps them all. "ticket" is saved with each event that
     | names no ticket. The hub report goes out at most once per "interval_seconds", and only when
     | the needs-you config has an address, a token and a health public key. See docs/command-log.md.
     */
    'command_log' => [
        'enabled' => env('MOLLY_COMMAND_LOG', true),
        'retention_days' => env('MOLLY_COMMAND_LOG_RETENTION_DAYS', 30),
        'events' => ['*'],
        'ticket' => env('MOLLY_TICKET'),
        'hub' => [
            'config_file' => env('NEEDS_YOU_CONFIG', (env('XDG_CONFIG_HOME') ?: env('HOME').'/.config').'/needs-you/config'),
            'send_on_record' => env('MOLLY_HUB_REPORTS', true),
            'reporter' => env('MOLLY_HUB_REPORTER', 'molly'),
            'interval_seconds' => 300,
            'timeout_seconds' => 5,
            'recent_commands' => 20,
        ],
    ],
    /*
     | When a task that has a Linear ticket passes verification, Molly tells the needs-you hub once.
     | Off unless an address and a machine token are set. "settings" is a file of `key = value` lines
     | with url and token, as the needs-you sender writes it. MOLLY_HUB_URL and MOLLY_HUB_TOKEN win
     | over the file. A pass the hub did not accept is tried again after "retry_seconds".
     */
    'hub' => [
        'settings' => env('MOLLY_HUB_SETTINGS', rtrim((string) env('HOME'), '/').'/.config/needs-you/molly'),
        'url' => env('MOLLY_HUB_URL'),
        'token' => env('MOLLY_HUB_TOKEN'),
        'timeout' => 3,
        'retry_seconds' => 300,
    ],
];
