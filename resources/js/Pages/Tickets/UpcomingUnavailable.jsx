import { Grad, Heading, Page } from '../../ui';

export default function UpcomingUnavailable({ error, path }) {
    return (
        <Page title="Upcoming tickets">
            <Heading kicker="Linear project" lede="This page reads a local copy of a Linear project. Molly could not read it.">
                No project snapshot <Grad>yet.</Grad>
            </Heading>
            <div className="notice stack">
                <p style={{ margin: 0 }}><code>{error}</code></p>
                <p style={{ margin: 0 }}>Snapshot: <code>{path}</code></p>
                <p style={{ margin: 0 }}>
                    In the Molly repository, run <code>LINEAR_API_KEY=... php scripts/linear/project-snapshot.php --fetch &lt;project-uuid&gt;</code>,
                    or point <code>MOLLY_LINEAR_PROJECT</code> at a copy.
                </p>
            </div>
        </Page>
    );
}
