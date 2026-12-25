use molly_loop::change::{Arrival, ChangeRecord, Provenance, Source};
use molly_loop::chunk::{
    Chunk, ChunkKind, Header, Neighbor, Neighbors, Size, changed, next_size, split_long,
};
use molly_loop::claim::Context;
use molly_loop::gaps::Gaps;

const SIGNATURE: &str = "add(string $id): bool";
/// Blocks end on lines 4, 7 and 10. The method ends on line 11.
const BODY: &str = "public function add(string $id): bool\n{\n    if ($this->has($id)) {\n    }\n    \
    foreach ($this->jobs as $job) {\n        $job->touch();\n    }\n    if ($id) {\n        \
    $this->store($id);\n    }\n}";

fn neighbor(title: &str) -> Neighbor {
    Neighbor {
        id: "a".repeat(64),
        title: title.to_owned(),
    }
}

fn chunk(symbol: &str, body: &str) -> Chunk {
    Chunk {
        path: "src/Queue.php".to_owned(),
        symbol: symbol.to_owned(),
        kind: ChunkKind::Code,
        header: Header {
            namespace: Some("Shop".to_owned()),
            class: Some("Queue".to_owned()),
            signature: Some(SIGNATURE.to_owned()),
            seam: None,
            neighbors: Neighbors {
                callers: vec![neighbor("Checkout::pay(): takes an order")],
                ..Neighbors::default()
            },
        },
        title: "Queue::add(): stores a job".to_owned(),
        summary: "Returns whether the job was new.".to_owned(),
        body: body.to_owned(),
        stories: vec!["story-1".to_owned()],
    }
}

fn missing(chunk: &Chunk) -> Vec<String> {
    let change = ChangeRecord::new(Arrival {
        source: Source::Prompt,
        source_id: "1".to_owned(),
        occurred_at: "2026-01-01T00:00:00Z".to_owned(),
        signal: "The second job is lost.".to_owned(),
        provenance: Provenance {
            recorded_by: "test".to_owned(),
            recorded_at: "2026-01-01T00:00:00Z".to_owned(),
            command_id: None,
            locator: None,
        },
        parent: None,
    })
    .unwrap();
    let mut gaps = Gaps::new(Context {
        change: &change,
        current: &[],
    });
    chunk.check("chunk", &mut gaps);
    gaps.into_list().into_iter().map(|gap| gap.field).collect()
}

fn bodies(pieces: &[Chunk]) -> Vec<usize> {
    let lines = |piece: &Chunk| piece.body.lines().count();
    pieces.iter().map(lines).collect()
}

fn joined(pieces: &[Chunk]) -> String {
    pieces.iter().map(|piece| piece.body.as_str()).collect()
}

#[test]
fn the_id_follows_the_path_and_symbol_only() {
    let one = chunk("Queue::add", BODY);
    let mut edited = chunk("Queue::add", "return true;");
    edited.title = "Another title".to_owned();
    assert_eq!(one.id(), edited.id());
    assert_ne!(one.content_sha256(), edited.content_sha256());

    // The stored ids depend on this exact form: the JSON list of the path and the symbol.
    let form = br#"["src/Queue.php","Queue::add"]"#;
    assert_eq!(one.id(), molly_verify::sha256_hex(form));

    let mut elsewhere = one.clone();
    elsewhere.path = "src/OldQueue.php".to_owned();
    assert_ne!(one.id(), elsewhere.id());
    assert_ne!(one.id(), chunk("Queue::remove", BODY).id());
}

#[test]
fn the_content_hash_is_the_digest_that_a_citation_pins() {
    let digest = molly_verify::sha256_hex(BODY.as_bytes());
    assert_eq!(chunk("Queue::add", BODY).content_sha256(), digest);
}

#[test]
fn each_size_adds_to_the_one_before() {
    let one = chunk("Queue::add", BODY);

    let title = one.at(Size::Title);
    assert_eq!(title.title, one.title);
    assert!(title.outline.is_none() && title.body.is_none());

    let signature = one.at(Size::Signature);
    assert_eq!(signature.outline.unwrap().header, one.header);
    assert!(signature.body.is_none());

    assert_eq!(one.at(Size::Body).body.as_deref(), Some(BODY));
    assert_eq!(next_size(Size::Title), Some(Size::Signature));
    assert_eq!(next_size(Size::Signature), Some(Size::Body));
    assert_eq!(next_size(Size::Body), None);
}

#[test]
fn the_full_size_shows_the_signature_once() {
    let whole = serde_json::to_string(&chunk("Queue::add", BODY).at(Size::Body)).unwrap();
    assert_eq!(whole.matches(SIGNATURE).count(), 1);

    let tail = chunk("Queue::add", "    return true;\n}").at(Size::Body);
    let header = tail.outline.unwrap().header;
    assert_eq!(header.signature.as_deref(), Some(SIGNATURE));
}

#[test]
fn a_complete_chunk_has_no_gaps() {
    assert!(missing(&chunk("Queue::add", BODY)).is_empty());
}

#[test]
fn the_check_lists_every_gap_at_once() {
    let mut one = chunk(" ", "\n");
    one.path = "../Queue.php".to_owned();
    one.title = "two\nlines".to_owned();
    one.summary = String::new();
    one.stories = vec![String::new()];
    one.header.signature = None;
    one.header.seam = Some(String::new());
    one.header.neighbors.tests = vec![Neighbor {
        id: "Queue::add".to_owned(),
        title: BODY.to_owned(),
    }];
    let expected = [
        "chunk.path",
        "chunk.symbol",
        "chunk.title",
        "chunk.summary",
        "chunk.body",
        "chunk.stories[0]",
        "chunk.header.signature",
        "chunk.header.seam",
        "chunk.header.neighbors.tests[0].id",
        "chunk.header.neighbors.tests[0].title",
    ];
    assert_eq!(missing(&one), expected);
}

#[test]
fn only_code_needs_a_signature() {
    let mut one = chunk("Retry a job", "Run the command again.");
    one.header = Header::default();
    assert_eq!(missing(&one), ["chunk.header.signature"]);
    one.kind = ChunkKind::Documentation;
    assert!(missing(&one).is_empty());
}

#[test]
fn a_long_unit_is_cut_only_where_a_block_ends() {
    let whole = chunk("Queue::add", BODY);
    // The order and repeats of the ends do not matter. Lines 0 and 99 are not in the body.
    let pieces = split_long(&whole, 7, &[10, 4, 7, 4, 0, 99]);
    assert_eq!(bodies(&pieces), [7, 4]);
    assert_eq!(joined(&pieces), BODY);
    assert_eq!(pieces[0].symbol, "Queue::add#1");
    assert_eq!(pieces[1].title, "Queue::add(): stores a job (part 2 of 2)");
    assert!(pieces.iter().all(|piece| piece.header == whole.header));
    assert!(pieces.iter().all(|piece| missing(piece).is_empty()));
}

#[test]
fn a_block_longer_than_the_limit_stays_whole() {
    let whole = chunk("Queue::add", BODY);
    let pieces = split_long(&whole, 2, &[7, 10]);
    assert_eq!(bodies(&pieces), [7, 3, 1]);
    assert_eq!(joined(&pieces), BODY);
    assert_eq!(split_long(&whole, 2, &[]), [whole]);
}

#[test]
fn a_unit_within_the_limit_keeps_its_id() {
    let whole = chunk("Queue::add", BODY);
    assert_eq!(
        split_long(&whole, 11, &[4, 7, 10]).as_slice(),
        std::slice::from_ref(&whole)
    );
    assert_eq!(split_long(&whole, 10, &[4, 7, 10]).len(), 2);
}

#[test]
fn line_endings_survive_and_no_piece_is_blank() {
    let body = "one\r\n\r\ntwo\r\n\r\n";
    let pieces = split_long(&chunk("notes", body), 1, &[1, 2, 3]);
    assert_eq!(joined(&pieces), body);
    assert_eq!(pieces.len(), 2);
    assert!(pieces.iter().all(|piece| missing(piece).is_empty()));
}

#[test]
fn the_ids_of_pieces_survive_an_edit_and_differ_from_each_other() {
    let before = split_long(&chunk("Queue::add", BODY), 7, &[4, 7, 10]);
    let edited = BODY.replace("store($id)", "keep($id)");
    let after = split_long(&chunk("Queue::add", &edited), 7, &[4, 7, 10]);
    let result = changed(&before, &after);
    assert_eq!(result.unchanged, [before[0].id()]);
    assert_eq!(result.changed, [before[1].id()]);
    assert!(result.added.is_empty() && result.removed.is_empty());
}

#[test]
fn two_readings_are_compared_by_content() {
    let old = ["same", "edited", "gone"].map(|symbol| chunk(symbol, "one"));
    let mut same = chunk("same", "one");
    same.summary = "A new summary.".to_owned();
    let new = [chunk("new", "one"), chunk("edited", "two"), same];
    let result = changed(&old, &new);
    assert_eq!(result.added, [new[0].id()]);
    assert_eq!(result.changed, [old[1].id()]);
    assert_eq!(result.removed, [old[2].id()]);
    assert_eq!(result.unchanged, [old[0].id()]);
}

#[test]
fn an_edit_to_one_of_two_chunks_with_the_same_id_is_seen() {
    let old = [chunk("Notes", "one"), chunk("Notes", "two")];
    let swapped = [old[1].clone(), old[0].clone()];
    assert_eq!(changed(&old, &swapped).unchanged, [old[0].id()]);
    let edited = [chunk("Notes", "three"), chunk("Notes", "two")];
    assert_eq!(changed(&old, &edited).changed, [old[0].id()]);
}
