import { Grad, Heading, Page } from '../../ui';

export default function Unavailable({ error, snapshot, curated }) {
    return (
        <Page title="Tickets">
            <Heading kicker="Linear snapshot" lede="The ticket screens read two files written by scripts/linear/ticket-graph.php. Molly could not read them.">
                No ticket map <Grad>yet.</Grad>
            </Heading>
            <div className="notice stack">
                <p style={{ margin: 0 }}><code>{error}</code></p>
                <p style={{ margin: 0 }}>Snapshot: <code>{snapshot}</code></p>
                <p style={{ margin: 0 }}>Curated order: <code>{curated}</code></p>
                <p style={{ margin: 0 }}>
                    Run <code>php scripts/linear/ticket-graph.php --render</code> in the Molly repository, or point
                    {' '}<code>MOLLY_TICKET_SNAPSHOT</code> and <code>MOLLY_TICKET_CURATED</code> at your copies.
                </p>
            </div>
        </Page>
    );
}
