use molly_knowledge::citation_check::{
    AbstentionOutcome, AbstentionReason, CITATION_CHECK_CONTRACT, CheckVerdict,
    CitationCheckOptions, CitationKind, CitationRef, CitationResolutionState, Claim, ClaimStatus,
    EvidenceGap, ResponseKind, SHARED_ANSWER_CHECK_COMPAT, StructuredResponse, ViolationCode,
    content_sha256, evaluate_abstention, verify_citations, verify_citations_with_options,
};
use molly_knowledge::evidence::{
    ApplicationSourceState, EvidenceBlocker, EvidenceBudget, EvidenceItem, EvidenceMode,
    EvidencePack, EvidenceScope, EvidenceSourceRef, EvidenceSources, FrameworkSourceState,
    SCHEMA_V2, WorkSourceState,
};
use molly_knowledge::namespaces::{GraphNamespace, SourceStatus, VersionCompatibility};

fn make_item(
    id: &str,
    namespace: GraphNamespace,
    kind: &str,
    source_id: &str,
    revision: &str,
    span: &str,
    content: &str,
) -> EvidenceItem {
    EvidenceItem {
        id: id.to_string(),
        namespace,
        kind: kind.to_string(),
        mandatory: true,
        source: EvidenceSourceRef {
            id: source_id.to_string(),
            revision: revision.to_string(),
            span: span.to_string(),
            sha256: content_sha256(content),
        },
        selection_reason: "test fixture".to_string(),
        content: content.to_string(),
    }
}

fn three_graph_pack(mode: EvidenceMode) -> EvidencePack {
    let fw_item = make_item(
        "framework:laravel/framework@12.4.1:routing.md",
        GraphNamespace::Framework,
        "framework_doc",
        "laravel/docs/12.x/routing.md",
        "docs-12-commit-111",
        "L1-L40",
        "Route::middleware(['auth'])->group(...) registers route middleware.",
    );
    let app_item = make_item(
        "app:routes/web.php:L12-L24",
        GraphNamespace::Application,
        "symbol_definition",
        "routes/web.php",
        "1832c23a",
        "L12-L24",
        "Route::get('/dashboard', DashboardController::class)->middleware('auth');",
    );
    let work_item = make_item(
        "work:MME-9606:acceptance:0",
        GraphNamespace::Work,
        "acceptance_criterion",
        "d27ec722-af7d-44e4-bb85-dd55e5c284d6",
        "wm-42",
        "acceptance[0]",
        "A Molly answer with an uncited claim fails the check.",
    );

    EvidencePack {
        schema: SCHEMA_V2.to_string(),
        mode,
        scope: EvidenceScope {
            workspace_id: "fixture-burdgen".to_string(),
            base_revision: "1832c23a".to_string(),
            task_id: Some("d27ec722-af7d-44e4-bb85-dd55e5c284d6".to_string()),
            policy_version: "1".to_string(),
        },
        sources: EvidenceSources {
            framework: FrameworkSourceState {
                status: SourceStatus::Available,
                manifest_sha256: Some("fw-manifest-sha".to_string()),
                package_version: Some("12.4.1".to_string()),
                docs_revision: Some("docs-12-commit-111".to_string()),
                compatibility: VersionCompatibility::Supported,
            },
            application: ApplicationSourceState {
                status: SourceStatus::Available,
                manifest_sha256: Some("app-manifest-sha".to_string()),
                revision: Some("1832c23a".to_string()),
            },
            work: WorkSourceState {
                status: SourceStatus::Available,
                manifest_sha256: Some("work-manifest-sha".to_string()),
                observed_at: Some("2026-12-19T14:00:00Z".to_string()),
                watermark: Some("wm-42".to_string()),
            },
            registered: Vec::new(),
        },
        budget: EvidenceBudget {
            max_context_tokens: 4096,
            estimated_tokens: 256,
            estimator: "bytes_div_4_v1".to_string(),
            provider_tokens: None,
        },
        items: vec![fw_item, app_item, work_item],
        omissions: vec![],
        blockers: vec![],
        pack_sha256: String::new(),
    }
    .freeze()
    .expect("freeze pack")
}

#[test]
fn grounded_three_graph_claims_pass_across_ask_plan_execute() {
    for mode in [EvidenceMode::Ask, EvidenceMode::Plan, EvidenceMode::Execute] {
        let pack = three_graph_pack(mode);
        let fw_sha = pack.items[0].source.sha256.clone();
        let app_sha = pack.items[1].source.sha256.clone();
        let work_sha = pack.items[2].source.sha256.clone();

        let response = StructuredResponse::answer(vec![
            Claim::new(
                "claim-fw",
                "Laravel 12.4.1 supports route group middleware via Route::middleware.",
                vec![
                    CitationRef::item("framework:laravel/framework@12.4.1:routing.md")
                        .with_source_id("laravel/docs/12.x/routing.md")
                        .with_revision("docs-12-commit-111")
                        .with_span("L1-L40")
                        .with_content_sha256(fw_sha)
                        .with_kind(CitationKind::FrameworkDoc),
                ],
            ),
            Claim::new(
                "claim-app",
                "The /dashboard route in routes/web.php attaches the auth middleware.",
                vec![
                    CitationRef::item("app:routes/web.php:L12-L24")
                        .with_source_id("routes/web.php")
                        .with_revision("1832c23a")
                        .with_span("L12-L24")
                        .with_content_sha256(app_sha)
                        .with_kind(CitationKind::PathLine),
                ],
            ),
            Claim::new(
                "claim-work",
                "MME-9606 requires answers with uncited claims to fail verification.",
                vec![
                    CitationRef::item("work:MME-9606:acceptance:0")
                        .with_revision("wm-42")
                        .with_span("acceptance[0]")
                        .with_content_sha256(work_sha)
                        .with_kind(CitationKind::WorkItem),
                ],
            ),
        ]);

        let report = verify_citations_with_options(
            &pack,
            &response,
            &CitationCheckOptions {
                verify_item_content_sha256: true,
            },
        )
        .expect("verify");

        assert_eq!(report.contract, CITATION_CHECK_CONTRACT);
        assert_eq!(report.shared_contract_compat, SHARED_ANSWER_CHECK_COMPAT);
        assert_eq!(report.mode, mode);
        assert!(report.pack_digest_valid);
        assert_eq!(report.verdict, CheckVerdict::Pass);
        assert!(report.is_accepted());
        assert!(!report.abstention.required);
        assert_eq!(
            report.abstention.outcome,
            AbstentionOutcome::GroundedAllowed
        );
        assert!(report.violations.is_empty());
        assert!(report.blockers.is_empty());
        assert_eq!(report.coverage.total_claims, 3);
        assert_eq!(report.coverage.cited_claims, 3);
        assert_eq!(report.coverage.verified_claims, 3);
        assert_eq!(report.coverage.uncited_claims, 0);
        assert_eq!(report.coverage.failed_claims, 0);
        assert_eq!(report.coverage.verified_citations, 3);
        assert_eq!(report.coverage.unverified_citations, 0);
        assert_eq!(report.coverage.withheld_citations, 0);
        assert_eq!(report.coverage.verified_claim_coverage_bps, 10_000);
        assert!(
            report
                .claims
                .iter()
                .all(|c| c.status == ClaimStatus::Verified)
        );
    }
}

#[test]
fn fabricated_id_wrong_span_revision_source_or_digest_fail_closed() {
    let pack = three_graph_pack(EvidenceMode::Ask);

    let response = StructuredResponse::answer(vec![
        Claim::new(
            "claim-unknown",
            "Fabricated citation ID.",
            vec![CitationRef::item("app:does/not/exist.php:L1-L5")],
        ),
        Claim::new(
            "claim-span",
            "Wrong span.",
            vec![CitationRef::item("app:routes/web.php:L12-L24").with_span("L99-L120")],
        ),
        Claim::new(
            "claim-source-rev",
            "Wrong source id and revision.",
            vec![
                CitationRef::item("app:routes/web.php:L12-L24")
                    .with_source_id("routes/api.php")
                    .with_revision("deadbeef"),
            ],
        ),
        Claim::new(
            "claim-digest",
            "Mismatched content_sha256.",
            vec![
                CitationRef::item("framework:laravel/framework@12.4.1:routing.md")
                    .with_content_sha256(
                        "0000000000000000000000000000000000000000000000000000000000000000",
                    ),
            ],
        ),
    ]);

    let report = verify_citations(&pack, &response).expect("verify");
    assert_eq!(report.verdict, CheckVerdict::Fail);
    assert!(!report.is_accepted());
    assert_eq!(report.coverage.verified_claims, 0);
    assert_eq!(report.coverage.failed_claims, 4);
    assert_eq!(report.coverage.unverified_citations, 4);
    assert_eq!(report.coverage.verified_claim_coverage_bps, 0);

    let codes: Vec<ViolationCode> = report.violations.iter().map(|v| v.code).collect();
    assert!(codes.contains(&ViolationCode::CitationUnknownItem));
    assert!(codes.contains(&ViolationCode::CitationSpanMismatch));
    assert!(codes.contains(&ViolationCode::CitationSourceMismatch));
    assert!(codes.contains(&ViolationCode::CitationRevisionMismatch));
    assert!(codes.contains(&ViolationCode::CitationDigestMismatch));
}

#[test]
fn framework_doc_kind_must_resolve_to_a_framework_item() {
    let pack = three_graph_pack(EvidenceMode::Ask);
    let app_sha = pack.items[1].source.sha256.clone();

    // Every pointer field matches the application item; only the kind claims framework docs.
    let response = StructuredResponse::answer(vec![Claim::new(
        "claim-app-as-docs",
        "Laravel 12.4.1 documents the auth middleware on /dashboard.",
        vec![
            CitationRef::item("app:routes/web.php:L12-L24")
                .with_source_id("routes/web.php")
                .with_revision("1832c23a")
                .with_span("L12-L24")
                .with_content_sha256(app_sha)
                .with_kind(CitationKind::FrameworkDoc),
        ],
    )]);

    let report = verify_citations(&pack, &response).expect("verify");
    assert_eq!(report.verdict, CheckVerdict::Fail);
    assert_eq!(report.claims[0].status, ClaimStatus::Failed);
    let resolution = &report.claims[0].citations[0];
    assert_eq!(resolution.state, CitationResolutionState::Unverified);
    assert_eq!(resolution.namespace, Some(GraphNamespace::Application));
    assert_eq!(
        resolution.violation_codes,
        vec![ViolationCode::CitationKindMismatch]
    );
}

#[test]
fn tampered_evidence_pack_digest_fails_closed_even_for_abstention() {
    let mut tampered = three_graph_pack(EvidenceMode::Ask);
    // Mutate item content after freezing without recomputing pack_sha256.
    tampered.items[0].content.push_str(" TAMPERED");

    let decision = evaluate_abstention(&tampered).expect("evaluate");
    assert!(decision.required);
    assert_eq!(decision.outcome, AbstentionOutcome::NoAnswerFound);
    assert_eq!(decision.reasons, vec![AbstentionReason::PackDigestInvalid]);

    let answer = StructuredResponse::answer(vec![Claim::new(
        "c1",
        "Claim citing tampered pack.",
        vec![CitationRef::item(
            "framework:laravel/framework@12.4.1:routing.md",
        )],
    )]);
    let report = verify_citations(&tampered, &answer).expect("verify");
    assert_eq!(report.verdict, CheckVerdict::Fail);
    assert!(!report.pack_digest_valid);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].code, ViolationCode::PackDigestInvalid);

    // Even an explicit NoAnswerFound must fail closed when the pack digest itself is invalid.
    let abstain = StructuredResponse::no_answer_found("Pack looks broken.");
    let abstain_report = verify_citations(&tampered, &abstain).expect("verify");
    assert_eq!(abstain_report.verdict, CheckVerdict::Fail);
    assert!(!abstain_report.pack_digest_valid);
    assert_eq!(
        abstain_report.violations[0].code,
        ViolationCode::PackDigestInvalid
    );
}

#[test]
fn item_content_digest_mismatch_caught_in_strict_mode_and_empty_digest_rejected() {
    let mut pack = three_graph_pack(EvidenceMode::Execute);
    pack.items[0].content = "Re-frozen content that disagrees with source.sha256".to_string();
    pack.items[1].source.sha256 = String::new();
    let pack = pack.freeze().expect("re-freeze");

    let response = StructuredResponse::answer(vec![
        Claim::new(
            "c-fw",
            "Cites item whose content disagrees with source.sha256.",
            vec![CitationRef::item(
                "framework:laravel/framework@12.4.1:routing.md",
            )],
        ),
        Claim::new(
            "c-app",
            "Cites item with empty source.sha256.",
            vec![CitationRef::item("app:routes/web.php:L12-L24")],
        ),
    ]);

    let report = verify_citations_with_options(
        &pack,
        &response,
        &CitationCheckOptions {
            verify_item_content_sha256: true,
        },
    )
    .expect("verify");
    assert_eq!(report.verdict, CheckVerdict::Fail);
    let codes: Vec<ViolationCode> = report.violations.iter().map(|v| v.code).collect();
    assert!(codes.contains(&ViolationCode::ItemContentDigestMismatch));
    assert!(codes.contains(&ViolationCode::ItemDigestMissing));
}

#[test]
fn missing_stale_invalid_unauthorized_overbudget_sources_trigger_abstention_and_fail_answers() {
    let cases = [
        (SourceStatus::Missing, AbstentionReason::SourceMissing),
        (SourceStatus::Stale, AbstentionReason::SourceStale),
        (SourceStatus::Invalid, AbstentionReason::SourceInvalid),
        (
            SourceStatus::Unauthorized,
            AbstentionReason::SourceUnauthorized,
        ),
        (
            SourceStatus::Unsupported,
            AbstentionReason::SourceUnsupported,
        ),
        (SourceStatus::OverBudget, AbstentionReason::SourceOverBudget),
    ];

    for (status, expected_reason) in cases {
        let mut pack = three_graph_pack(EvidenceMode::Plan);
        pack.sources.application.status = status;
        let pack = pack.freeze().expect("freeze");

        let decision = evaluate_abstention(&pack).expect("evaluate");
        assert!(
            decision.required,
            "status {status:?} must require abstention"
        );
        assert_eq!(decision.outcome, AbstentionOutcome::NoAnswerFound);
        assert!(decision.reasons.contains(&expected_reason));

        let answer = StructuredResponse::answer(vec![Claim::new(
            "c-app",
            "Claim relying on non-available application graph.",
            vec![CitationRef::item("app:routes/web.php:L12-L24")],
        )]);
        let report = verify_citations(&pack, &answer).expect("verify answer");
        assert_eq!(report.verdict, CheckVerdict::Fail);
        assert!(report.abstention.required);
        let codes: Vec<ViolationCode> = report.violations.iter().map(|v| v.code).collect();
        assert!(codes.contains(&ViolationCode::AbstentionRequired));
        if status == SourceStatus::Unauthorized {
            assert!(codes.contains(&ViolationCode::SourceUnauthorized));
            assert_eq!(report.coverage.withheld_citations, 1);
            assert_eq!(
                report.claims[0].citations[0].state,
                CitationResolutionState::Withheld
            );
        } else {
            assert!(codes.contains(&ViolationCode::SourceNotAvailable));
            assert_eq!(report.coverage.unverified_citations, 1);
            assert_eq!(
                report.claims[0].citations[0].state,
                CitationResolutionState::Unverified
            );
        }

        // Explicit abstention response is accepted when pack has blocking status.
        let abstain = StructuredResponse::no_answer_found(format!(
            "Cannot answer: application graph is {}.",
            status.as_str()
        ))
        .with_gaps(vec![EvidenceGap {
            code: "APP_SOURCE_BLOCKED".to_string(),
            namespace: Some(GraphNamespace::Application),
            message: format!("Application graph status is {}.", status.as_str()),
        }]);
        let abstain_report = verify_citations(&pack, &abstain).expect("verify abstain");
        assert_eq!(abstain_report.verdict, CheckVerdict::NoAnswerFound);
        assert!(abstain_report.is_accepted());
        assert!(abstain_report.violations.is_empty());
        assert_eq!(abstain_report.coverage.declared_gaps, 1);
    }
}

#[test]
fn incompatible_unknown_missing_docs_framework_versions_fail_answers_and_accept_abstention() {
    let cases = [
        (
            VersionCompatibility::Incompatible,
            AbstentionReason::FrameworkVersionIncompatible,
        ),
        (
            VersionCompatibility::Unknown,
            AbstentionReason::FrameworkVersionUnknown,
        ),
        (
            VersionCompatibility::MissingDocs,
            AbstentionReason::FrameworkDocsMissing,
        ),
    ];

    for (compat, expected_reason) in cases {
        let mut pack = three_graph_pack(EvidenceMode::Ask);
        pack.sources.framework.compatibility = compat;
        let pack = pack.freeze().expect("freeze");

        let answer = StructuredResponse::answer(vec![Claim::new(
            "c-fw",
            "Framework claim under non-supported compatibility.",
            vec![CitationRef::item(
                "framework:laravel/framework@12.4.1:routing.md",
            )],
        )]);
        let report = verify_citations(&pack, &answer).expect("verify");
        assert_eq!(report.verdict, CheckVerdict::Fail);
        assert!(report.abstention.required);
        assert!(report.abstention.reasons.contains(&expected_reason));
        let codes: Vec<ViolationCode> = report.violations.iter().map(|v| v.code).collect();
        assert!(codes.contains(&ViolationCode::FrameworkVersionUnsupported));
        assert!(codes.contains(&ViolationCode::AbstentionRequired));

        let abstain = StructuredResponse::no_answer_found(format!(
            "No answer found: framework docs compatibility is {}.",
            compat.as_str()
        ));
        let abstain_report = verify_citations(&pack, &abstain).expect("verify abstain");
        assert_eq!(abstain_report.verdict, CheckVerdict::NoAnswerFound);
        assert!(abstain_report.is_accepted());
    }
}

#[test]
fn not_applicable_namespace_does_not_block_other_namespaces_but_cannot_be_cited() {
    let mut pack = three_graph_pack(EvidenceMode::Ask);
    pack.sources.work.status = SourceStatus::NotApplicable;
    let pack = pack.freeze().expect("freeze");

    // Citing available framework + application passes when work is NotApplicable.
    let ok_response = StructuredResponse::answer(vec![Claim::new(
        "c-fw",
        "Framework claim only.",
        vec![CitationRef::item(
            "framework:laravel/framework@12.4.1:routing.md",
        )],
    )]);
    let ok_report = verify_citations(&pack, &ok_response).expect("verify");
    assert_eq!(ok_report.verdict, CheckVerdict::Pass);
    assert!(!ok_report.abstention.required);

    // Citing an item from the NotApplicable namespace fails closed.
    let bad_response = StructuredResponse::answer(vec![Claim::new(
        "c-work",
        "Work claim despite work being not_applicable.",
        vec![CitationRef::item("work:MME-9606:acceptance:0")],
    )]);
    let bad_report = verify_citations(&pack, &bad_response).expect("verify");
    assert_eq!(bad_report.verdict, CheckVerdict::Fail);
    assert_eq!(
        bad_report.violations[0].code,
        ViolationCode::SourceNotAvailable
    );
}

#[test]
fn uncited_claims_empty_answers_and_invalid_abstentions_are_rejected() {
    let pack = three_graph_pack(EvidenceMode::Ask);

    // Mixed cited + uncited claims -> fails with 5000 bps coverage.
    let mixed = StructuredResponse::answer(vec![
        Claim::new(
            "c-cited",
            "Cited claim.",
            vec![CitationRef::item("app:routes/web.php:L12-L24")],
        ),
        Claim::new("c-uncited", "Uncited factual claim.", vec![]),
    ]);
    let report = verify_citations(&pack, &mixed).expect("verify");
    assert_eq!(report.verdict, CheckVerdict::Fail);
    assert_eq!(report.coverage.total_claims, 2);
    assert_eq!(report.coverage.cited_claims, 1);
    assert_eq!(report.coverage.verified_claims, 1);
    assert_eq!(report.coverage.uncited_claims, 1);
    assert_eq!(report.coverage.verified_claim_coverage_bps, 5_000);
    assert_eq!(report.claims[1].status, ClaimStatus::Uncited);
    assert_eq!(report.violations[0].code, ViolationCode::UncitedClaim);

    // Empty Answer -> rejected with EmptyAnswer.
    let empty = StructuredResponse::answer(vec![]);
    let empty_report = verify_citations(&pack, &empty).expect("verify empty");
    assert_eq!(empty_report.verdict, CheckVerdict::Fail);
    assert_eq!(empty_report.violations[0].code, ViolationCode::EmptyAnswer);

    // NoAnswerFound with blank reason -> rejected.
    let blank_abstain = StructuredResponse::no_answer_found("   ");
    let blank_report = verify_citations(&pack, &blank_abstain).expect("verify blank abstain");
    assert_eq!(blank_report.verdict, CheckVerdict::Fail);
    assert_eq!(
        blank_report.violations[0].code,
        ViolationCode::AbstentionReasonMissing
    );

    // NoAnswerFound smuggling claims -> rejected.
    let smuggled = StructuredResponse {
        kind: ResponseKind::NoAnswerFound,
        claims: vec![Claim::new(
            "c1",
            "Smuggled claim.",
            vec![CitationRef::item("app:routes/web.php:L12-L24")],
        )],
        gaps: vec![],
        abstention_reason: Some("No answer found.".to_string()),
    };
    let smuggled_report = verify_citations(&pack, &smuggled).expect("verify smuggled");
    assert_eq!(smuggled_report.verdict, CheckVerdict::Fail);
    assert_eq!(
        smuggled_report.violations[0].code,
        ViolationCode::AbstentionWithClaims
    );

    // Valid explicit NoAnswerFound on healthy pack (when retrieved items don't answer the question).
    let valid_abstain =
        StructuredResponse::no_answer_found("Retrieved items do not address the billing query.");
    let valid_abstain_report = verify_citations(&pack, &valid_abstain).expect("verify");
    assert_eq!(valid_abstain_report.verdict, CheckVerdict::NoAnswerFound);
    assert!(valid_abstain_report.is_accepted());
    assert_eq!(
        valid_abstain_report.abstention.reasons,
        vec![AbstentionReason::ExplicitAbstention]
    );
}

#[test]
fn empty_pack_and_explicit_pack_blockers_require_abstention() {
    let mut empty_pack = three_graph_pack(EvidenceMode::Ask);
    empty_pack.items.clear();
    let empty_pack = empty_pack.freeze().expect("freeze");

    let decision = evaluate_abstention(&empty_pack).expect("evaluate");
    assert!(decision.required);
    assert!(
        decision
            .reasons
            .contains(&AbstentionReason::NoEvidenceItems)
    );

    let mut blocked_pack = three_graph_pack(EvidenceMode::Execute);
    blocked_pack.blockers.push(EvidenceBlocker {
        code: "MANDATORY_TEST_MISSING".to_string(),
        namespace: GraphNamespace::Application,
        status: SourceStatus::Missing,
        message: "Protected test file missing from frozen revision.".to_string(),
        referent: Some("tests/Feature/AuthTest.php".to_string()),
    });
    let blocked_pack = blocked_pack.freeze().expect("freeze");

    let blocked_decision = evaluate_abstention(&blocked_pack).expect("evaluate");
    assert!(blocked_decision.required);
    assert!(
        blocked_decision
            .reasons
            .contains(&AbstentionReason::PackBlockerPresent)
    );
    assert!(
        blocked_decision
            .reasons
            .contains(&AbstentionReason::SourceMissing)
    );

    let answer = StructuredResponse::answer(vec![Claim::new(
        "c1",
        "Proceeding despite blocker.",
        vec![CitationRef::item("app:routes/web.php:L12-L24")],
    )]);
    let report = verify_citations(&blocked_pack, &answer).expect("verify");
    assert_eq!(report.verdict, CheckVerdict::Fail);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.code == ViolationCode::AbstentionRequired)
    );
}

#[test]
fn deterministic_violation_ordering_and_canonical_json_stability() {
    let mut pack_a = three_graph_pack(EvidenceMode::Ask);
    pack_a.sources.work.status = SourceStatus::Stale;
    pack_a.sources.framework.compatibility = VersionCompatibility::Incompatible;
    pack_a.blockers.push(EvidenceBlocker {
        code: "B_SECOND".to_string(),
        namespace: GraphNamespace::Work,
        status: SourceStatus::Stale,
        message: "Second blocker.".to_string(),
        referent: None,
    });
    pack_a.blockers.push(EvidenceBlocker {
        code: "A_FIRST".to_string(),
        namespace: GraphNamespace::Application,
        status: SourceStatus::Missing,
        message: "First blocker.".to_string(),
        referent: None,
    });
    let pack_a = pack_a.freeze().expect("freeze a");

    // Reverse blocker insertion order and gap insertion order; violations & blockers must still sort identically.
    let mut pack_b = three_graph_pack(EvidenceMode::Ask);
    pack_b.sources.work.status = SourceStatus::Stale;
    pack_b.sources.framework.compatibility = VersionCompatibility::Incompatible;
    pack_b.blockers.push(EvidenceBlocker {
        code: "A_FIRST".to_string(),
        namespace: GraphNamespace::Application,
        status: SourceStatus::Missing,
        message: "First blocker.".to_string(),
        referent: None,
    });
    pack_b.blockers.push(EvidenceBlocker {
        code: "B_SECOND".to_string(),
        namespace: GraphNamespace::Work,
        status: SourceStatus::Stale,
        message: "Second blocker.".to_string(),
        referent: None,
    });
    let pack_b = pack_b.freeze().expect("freeze b");

    let resp_a = StructuredResponse::answer(vec![
        Claim::new("c2", "Uncited.", vec![]),
        Claim::new(
            "c1",
            "Bad span and unknown id.",
            vec![
                CitationRef::item("app:routes/web.php:L12-L24").with_span("wrong"),
                CitationRef::item("unknown:id"),
            ],
        ),
    ])
    .with_gaps(vec![
        EvidenceGap {
            code: "GAP_Z".to_string(),
            namespace: Some(GraphNamespace::Work),
            message: "Work stale.".to_string(),
        },
        EvidenceGap {
            code: "GAP_A".to_string(),
            namespace: Some(GraphNamespace::Framework),
            message: "Framework incompatible.".to_string(),
        },
    ]);

    let resp_b = StructuredResponse::answer(vec![
        Claim::new("c2", "Uncited.", vec![]),
        Claim::new(
            "c1",
            "Bad span and unknown id.",
            vec![
                CitationRef::item("unknown:id"),
                CitationRef::item("app:routes/web.php:L12-L24").with_span("wrong"),
            ],
        ),
    ])
    .with_gaps(vec![
        EvidenceGap {
            code: "GAP_A".to_string(),
            namespace: Some(GraphNamespace::Framework),
            message: "Framework incompatible.".to_string(),
        },
        EvidenceGap {
            code: "GAP_Z".to_string(),
            namespace: Some(GraphNamespace::Work),
            message: "Work stale.".to_string(),
        },
    ]);

    let rep_a1 = verify_citations(&pack_a, &resp_a).expect("a1");
    let rep_a2 = verify_citations(&pack_a, &resp_a).expect("a2");
    let rep_b = verify_citations(&pack_b, &resp_b).expect("b");

    // Repeated runs on the same input are byte-identical.
    assert_eq!(
        rep_a1.to_canonical_json().expect("json a1"),
        rep_a2.to_canonical_json().expect("json a2")
    );
    // Violations, blockers, abstention reasons, and gaps have identical deterministic order across permutations.
    assert_eq!(rep_a1.violations, rep_b.violations);
    assert_eq!(rep_a1.blockers, rep_b.blockers);
    assert_eq!(rep_a1.abstention, rep_b.abstention);
    assert_eq!(rep_a1.gaps, rep_b.gaps);
}
