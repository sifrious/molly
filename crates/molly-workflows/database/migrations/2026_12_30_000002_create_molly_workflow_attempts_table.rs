use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("molly_workflow_attempts", |table| {
            table.string("attempt_key").primary();
            table.string("runner");
            table.string("ticket");
            table.integer("attempt");
            table.string("run_id").length(36);
            table.index(["runner", "ticket", "attempt"]);
        })
        .await
}
