//! Compares the exported graph of a small Laravel app with the written list of its links.

use std::collections::BTreeSet;
use std::path::PathBuf;

use molly_knowledge::app_index::{AppSourceFile, index_application};
use molly_knowledge::shared_graph::{shared_graph_lines, shared_graph_of_directory};
use molly_knowledge::store::KnowledgeStore;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shared-graph")
}

fn exported() -> Vec<String> {
    shared_graph_of_directory(&fixture().join("app")).expect("read the app")
}

#[test]
fn the_exported_graph_matches_the_written_list() {
    let expected = std::fs::read_to_string(fixture().join("expected.txt")).expect("expected list");
    let expected: BTreeSet<&str> = expected.lines().collect();
    let lines = exported();
    let actual: BTreeSet<&str> = lines.iter().map(String::as_str).collect();

    let missing: Vec<_> = expected.difference(&actual).collect();
    let unexpected: Vec<_> = actual.difference(&expected).collect();
    assert!(
        missing.is_empty() && unexpected.is_empty(),
        "missing: {missing:#?}\nunexpected: {unexpected:#?}"
    );
}

#[test]
fn an_unindexed_workspace_has_no_graph() {
    let store = KnowledgeStore::open_in_memory().expect("store");
    assert!(shared_graph_lines(&store, "shop").expect("read").is_none());
}

fn exported_files(files: &[(&str, &str)]) -> Vec<String> {
    let files: Vec<AppSourceFile> = files
        .iter()
        .map(|(path, content)| AppSourceFile {
            path: (*path).to_string(),
            content: (*content).to_string(),
        })
        .collect();
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    index_application(&mut store, "shop", "r1", &files, "0").expect("index the files");
    shared_graph_lines(&store, "shop")
        .expect("read the graph")
        .expect("an indexed workspace")
}

fn has(lines: &[String], line: &str) -> bool {
    lines.iter().any(|known| known == line)
}

#[test]
fn a_route_takes_its_address_name_middleware_and_controller_from_its_groups() {
    let lines = exported_files(&[
        (
            "bootstrap/app.php",
            "<?php\nuse App\\Http\\Middleware\\Staff;\nreturn app()->withMiddleware(function ($m) { $m->alias(['staff' => Staff::class]); });",
        ),
        (
            "app/Http/Middleware/Staff.php",
            "<?php\nnamespace App\\Http\\Middleware;\nclass Staff { public function handle($r) {} }",
        ),
        (
            "app/Http/Controllers/ReportController.php",
            "<?php\nnamespace App\\Http\\Controllers;\nclass ReportController {\n    public function show() { return to_route('admin.reports.show'); }\n}",
        ),
        (
            "routes/api.php",
            "<?php\nuse App\\Http\\Controllers\\ReportController;\nRoute::prefix('admin')->name('admin.')->middleware('staff:full')->group(function () {\n    Route::controller(ReportController::class)->group(function () {\n        Route::get('reports/{id}', 'show')->name('reports.show');\n    });\n});",
        ),
    ]);
    let route = "route:GET /api/admin/reports/{id}";
    let action = "method:App\\Http\\Controllers\\ReportController::show";
    assert!(
        has(&lines, &format!("handled_by | {route} | {action}")),
        "{lines:#?}"
    );
    assert!(
        has(&lines, &format!("navigates | {action} | {route}")),
        "{lines:#?}"
    );
    assert!(
        has(
            &lines,
            &format!("passes_through | {route} | class:App\\Http\\Middleware\\Staff")
        ),
        "{lines:#?}"
    );
}

#[test]
fn a_view_variable_with_two_classes_reads_no_column() {
    let page = |class: &str, model: &str| {
        format!(
            "<?php\nnamespace App\\Livewire;\nuse App\\Models\\{model};\nuse Livewire\\Component;\nclass {class} extends Component {{\n    public {model} $item;\n    public function render() {{ return view('item'); }}\n}}"
        )
    };
    let model = |name: &str| {
        format!(
            "<?php\nnamespace App\\Models;\nuse Illuminate\\Database\\Eloquent\\Model;\nclass {name} extends Model {{}}"
        )
    };
    let (order, invoice) = (model("Order"), model("Invoice"));
    let (order_page, invoice_page) = (page("OrderPage", "Order"), page("InvoicePage", "Invoice"));
    let migration = "<?php\nclass T { public function up() {\n    Schema::create('orders', function ($table) { $table->string('status'); });\n    Schema::create('invoices', function ($table) { $table->string('status'); });\n} }";
    let mut files = vec![
        ("app/Models/Order.php", order.as_str()),
        ("app/Models/Invoice.php", invoice.as_str()),
        ("database/migrations/1_tables.php", migration),
        (
            "resources/views/item.blade.php",
            "<p>{{ $item->status }}</p>",
        ),
        ("app/Livewire/OrderPage.php", order_page.as_str()),
    ];
    assert!(has(
        &exported_files(&files),
        "reads | view:item | column:orders.status"
    ));

    files.push(("app/Livewire/InvoicePage.php", invoice_page.as_str()));
    let lines = exported_files(&files);
    assert!(
        !lines
            .iter()
            .any(|line| line.starts_with("reads | view:item")),
        "{lines:#?}"
    );
}

#[test]
fn scripts_and_comments_in_a_view_add_no_links() {
    let lines = exported_files(&[(
        "resources/views/page.blade.php",
        "{{-- <x-hidden /> @include('hidden') --}}\n<script>function save() { return test('x', 1); }</script>\n<a href=\"mail@example.test\">Mail</a>\n@include('shown')",
    )]);
    assert_eq!(
        lines,
        [
            "declares | file:resources/views/page.blade.php | view:page",
            "renders | view:page | view:shown",
        ]
    );
}
