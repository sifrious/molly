use super::*;

fn dir(label: &str) -> PathBuf {
    let dir = molly_verify::scratch_dir(label);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

#[test]
fn a_live_lease_rejects_a_second_holder_and_an_expired_one_is_reclaimed() {
    let dir = dir("lease-reclaim");
    let (first, previous) = Lease::acquire(&dir, "r", 300).expect("first");
    assert!(matches!(previous, Previous::None));

    let contender = Lease::acquire(&dir, "r", 300).expect_err("held");
    assert_eq!(contender.code(), "already_leased");

    // Simulate kill -9: the heartbeat stops and nothing releases the lease.
    let mut crashed = first;
    crashed.stop_heartbeat();
    std::thread::sleep(Duration::from_millis(350));

    let (second, previous) = Lease::acquire(&dir, "r", 300).expect("reclaimed");
    assert_eq!(second.epoch, 2);
    assert!(matches!(previous, Previous::Expired { epoch: 1, .. }));
    assert_eq!(crashed.check().expect_err("fenced").code(), "foreign_lease");
    second.check().expect("holder");
}

#[test]
fn the_heartbeat_keeps_a_lease_past_its_ttl_and_release_frees_it() {
    // The heartbeat renews at a third of the TTL, so a TTL of 900 ms tolerates a
    // stall of about 600 ms in the heartbeat thread before the lease could lapse. The
    // test holds the lease for twice its TTL and checks it all along, rather than
    // betting that a 150 ms lease survives one sleep on a busy machine.
    let ttl = 900;
    let dir = dir("lease-heartbeat");
    let (lease, _) = Lease::acquire(&dir, "r", ttl).expect("lease");
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_millis(2 * ttl) {
        lease.check().expect("renewed");
        std::thread::sleep(Duration::from_millis(100));
    }
    lease.check().expect("renewed past its ttl");
    assert_eq!(
        Lease::acquire(&dir, "r", ttl).expect_err("held").code(),
        "already_leased"
    );

    lease.release().expect("release");
    let (next, previous) = Lease::acquire(&dir, "r", ttl).expect("free");
    assert!(matches!(previous, Previous::Released { epoch: 1 }));
    assert_eq!(next.epoch, 2);
}

#[test]
fn a_corrupt_lease_file_is_an_error_not_no_lease() {
    for (label, bytes) in [
        ("garbage", b"{ not json".as_slice()),
        ("empty", b"".as_slice()),
        ("wrong shape", b"{\"epoch\": 3}".as_slice()),
        ("not an object", b"[1, 2]".as_slice()),
    ] {
        let dir = dir("lease-corrupt");
        std::fs::write(dir.join("lease.json"), bytes).expect("write");

        let error = Lease::acquire(&dir, "r", 300).expect_err(label);
        assert_eq!(error.code(), "lease_io_error", "{label}");
        assert_eq!(
            std::fs::read(dir.join("lease.json")).expect("read"),
            bytes,
            "{label}: the file is left alone"
        );
    }
}

#[test]
fn a_lease_that_goes_corrupt_while_held_fails_the_fence() {
    let dir = dir("lease-corrupt-held");
    let (lease, _) = Lease::acquire(&dir, "r", 5_000).expect("lease");
    std::fs::write(dir.join("lease.json"), b"{ not json").expect("corrupt");

    assert_eq!(lease.check().expect_err("fenced").code(), "lease_io_error");
    assert_eq!(
        lease.release().expect_err("no release").code(),
        "lease_io_error"
    );
}

#[test]
fn the_holder_names_this_process_in_the_lease_file_without_the_token() {
    let dir = dir("lease-holder");
    let (lease, _) = Lease::acquire(&dir, "r", 1000).expect("lease");
    let on_disk: Value =
        serde_json::from_slice(&std::fs::read(dir.join("lease.json")).expect("lease file"))
            .expect("json");
    assert_eq!(holder(), on_disk["holder"]);
    assert_eq!(
        holder(),
        json!({"pid": std::process::id(), "node": "local"})
    );
    assert_eq!(on_disk["token"], lease.token.as_str());
    assert!(!holder().to_string().contains(&lease.token));
}

#[test]
fn the_lease_file_and_the_journal_give_a_lease_the_same_name() {
    let dir = dir("lease-name");
    let (lease, _) = Lease::acquire(&dir, "run-a", 60_000).expect("lease");
    let file = read_lease(&dir.join("lease.json"))
        .expect("readable")
        .expect("there");
    let entry = json!({"phase": "lease_acquired", "epoch": lease.epoch});
    assert_eq!(
        file["lease_id"],
        crate::view::lease("run-a", &entry)["lease_id"]
    );
    assert_eq!(file["lease_id"], "lease:run-a:1");
}
