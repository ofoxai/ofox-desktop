use super::*;
use crate::services::session_native_activity::NativeActivityEvent;

fn entry() -> Entry {
    let mut entry = empty_entry(1);
    entry.status = "ok".into();
    entry.sessions.push(SessionDescriptor {
        identity: SessionIdentity {
            key: "session".into(),
            tool_id: "codex".into(),
            project: Project::Known("project".into()),
            verified_root_key: None,
        },
        native_session_id: "native".into(),
        title: "title".into(),
        project_label: None,
        project_path: None,
        manager_key: None,
        source_available: true,
        messages_supported: true,
        message_reasons: vec![],
    });
    entry.facts.push(UsageFact {
        event_key: "fact".into(),
        session_key: Some("session".into()),
        tool_id: "codex".into(),
        source_id: "source".into(),
        model: "model".into(),
        at_ms: 1,
        buckets: [1, 2, 3, 4],
        complete: true,
        cache_write_1h: 0,
        cache_write_ttl_known: true,
    });
    entry.messages.push(MessageEvent {
        session_key: "session".into(),
        native_id: "message".into(),
        at_ms: 1,
        role: Role::User,
        main: true,
    });
    entry.native_activity.push(NativeActivityEvent {
        session_key: "session".into(),
        event_key: "activity".into(),
        at_ms: 1,
        main: true,
        stream_key: "stream".into(),
    });
    entry
}

#[test]
fn healthy_coverage_skips_conflict_marking_after_complete_preflight() {
    let mut entry = entry();
    entry.native_activity = (0..2000)
        .map(|n| NativeActivityEvent {
            event_key: format!("{n:064x}").into(),
            at_ms: n,
            ..entry.native_activity[0].clone()
        })
        .collect();
    let mut entries = vec![("source".into(), entry)];
    let expected = serde_json::to_value(&entries).unwrap();
    COVERAGE_MARKING_VISITS.set(0);
    let mut coverage = BTreeMap::new();
    reconcile_coverage(&mut entries, &mut coverage);
    assert_eq!(serde_json::to_value(&entries).unwrap(), expected);
    assert!(coverage.is_empty());
    assert_eq!(
        COVERAGE_MARKING_VISITS.get(),
        0,
        "healthy histories need complete preflight, but no second conflict-marking pass"
    );
}

#[test]
fn coverage_conflict_indexes_match_the_original_ordered_algorithm() {
    for variant in 0..64 {
        for identity in [
            "activity".to_owned(),
            format!("{:064x}", 15),
            "ABCDEF".repeat(10) + "ABCD",
            "活动\0键".into(),
        ] {
            let mut a = entry();
            a.native_activity[0].event_key = identity.into();
            // Exercise the real packed/plain activity decoder on all identities.
            a = serde_json::from_value(serde_json::to_value(a).unwrap()).unwrap();
            let mut b = a.clone();
            if variant & 1 != 0 {
                b.facts[0].buckets[0] += 1;
            }
            if variant & 2 != 0 {
                b.messages[0].at_ms += 1;
            }
            if variant & 4 != 0 {
                b.native_activity[0].at_ms += 1;
            }
            if variant & 8 != 0 {
                b.native_activity[0].main = false;
            }
            b.native_activity[0].stream_key = "different-stream".into();
            if variant & 16 != 0 {
                b.sessions[0].identity.project = Project::Unknown;
            }
            if variant & 32 != 0 {
                b.priority = 1;
            }
            for omitted in 0..3 {
                let mut entries = vec![
                    ("A".into(), a.clone()),
                    ("B".into(), b.clone()),
                    ("A-again".into(), a.clone()),
                ];
                if omitted == 1 {
                    entries[1].1.available = false;
                }
                if omitted == 2 {
                    entries[1].1.status = "failed".into();
                }
                let mut expected = entries.clone();
                let mut actual_coverage = BTreeMap::new();
                let mut expected_coverage = BTreeMap::new();
                reconcile_coverage(&mut entries, &mut actual_coverage);
                reference_reconcile_coverage(&mut expected, &mut expected_coverage);
                assert_eq!(
                    serde_json::to_value((&entries, &actual_coverage)).unwrap(),
                    serde_json::to_value((&expected, &expected_coverage)).unwrap(),
                    "variant {variant}, omitted {omitted}"
                );
            }
        }
    }
}

#[test]
fn interleaved_activity_runs_match_the_original_compound_key_index() {
    let sessions = ["A", "B", "A", "A", "B", "", "会话\0", "A"];
    let identities = ["plain".to_owned(), format!("{:064x}", 15), "A".repeat(64)];
    for round in 0..8 {
        let mut entries = Vec::new();
        for source in 0..4 {
            let mut value = entry();
            value.native_activity = (0..40)
                .map(|n| NativeActivityEvent {
                    // Allocate separately even when adjacent text is equal.
                    session_key: Arc::from(sessions[(n + source) % sessions.len()]),
                    event_key: identities[(n + round) % identities.len()].clone().into(),
                    at_ms: ((n + source * (round & 1)) % 3) as i64,
                    main: (n + source * (round & 2)) % 3 == 0,
                    stream_key: format!("stream-{}", n % 2).into(),
                })
                .collect();
            if source == 1 && round & 4 != 0 {
                value.status = "failed".into();
            }
            if source == 2 && round & 2 != 0 {
                value.available = false;
            }
            entries.push((format!("source-{source}"), value));
        }
        let mut empty = empty_entry(1);
        empty.status = "ok".into();
        entries.push(("empty".into(), empty));
        let mut expected = entries.clone();
        let mut actual_coverage = BTreeMap::new();
        let mut expected_coverage = BTreeMap::new();
        reconcile_coverage(&mut entries, &mut actual_coverage);
        reference_reconcile_coverage(&mut expected, &mut expected_coverage);
        assert_eq!(
            serde_json::to_value((&entries, &actual_coverage)).unwrap(),
            serde_json::to_value((&expected, &expected_coverage)).unwrap(),
            "interleaved round {round}"
        );
    }
}

fn reference_reconcile_coverage(
    entries: &mut [(String, Entry)],
    coverage: &mut BTreeMap<
        String,
        crate::services::session_analytics_listing::ThreadUsageCoverage,
    >,
) {
    let mut facts = BTreeMap::new();
    let mut messages = BTreeMap::new();
    let mut activity = BTreeMap::new();
    let mut metadata = BTreeMap::new();
    let mut bad_facts = BTreeSet::new();
    let mut bad_messages = BTreeSet::new();
    let mut bad_activity = BTreeSet::new();
    let mut bad_metadata = BTreeSet::new();
    for (_, entry) in entries
        .iter()
        .filter(|(_, entry)| entry.available && entry.status != "failed")
    {
        for fact in &entry.facts {
            if facts
                .insert(fact.event_key.as_str(), fact)
                .is_some_and(|prior| prior != fact)
            {
                bad_facts.insert(fact.event_key.clone());
            }
        }
        for message in &entry.messages {
            let key = (message.session_key.as_str(), message.native_id.as_str());
            if messages
                .insert(key, message)
                .is_some_and(|prior| prior != message)
            {
                bad_messages.insert((message.session_key.clone(), message.native_id.clone()));
            }
        }
        for event in &entry.native_activity {
            let key = (event.session_key.as_ref(), &event.event_key);
            if activity
                .insert(key, (event.at_ms, event.main))
                .is_some_and(|prior| prior != (event.at_ms, event.main))
            {
                bad_activity.insert((event.session_key.clone(), event.event_key.clone()));
            }
        }
        for session in &entry.sessions {
            if metadata
                .insert(
                    session.identity.key.as_str(),
                    (entry.priority, &session.identity),
                )
                .is_some_and(|(priority, prior)| {
                    priority == entry.priority && prior != &session.identity
                })
            {
                bad_metadata.insert(session.identity.key.clone());
            }
        }
    }
    // Drop borrowed maps before updating their owners.
    drop((facts, messages, activity, metadata));
    for (_, entry) in entries
        .iter_mut()
        .filter(|(_, entry)| entry.available && entry.status != "failed")
    {
        for fact in entry
            .facts
            .iter()
            .filter(|fact| bad_facts.contains(&fact.event_key))
        {
            note_thread_usage_gap(coverage, fact, "conflictingUsageReplica");
        }
        let usage = entry.facts.iter().any(|f| bad_facts.contains(&f.event_key));
        let message = entry
            .messages
            .iter()
            .any(|m| bad_messages.contains(&(m.session_key.clone(), m.native_id.clone())));
        let runtime = entry
            .native_activity
            .iter()
            .any(|e| bad_activity.contains(&(e.session_key.clone(), e.event_key.clone())));
        let meta = entry
            .sessions
            .iter()
            .any(|s| bad_metadata.contains(&s.identity.key));
        for (affected, reason) in [
            (usage, "conflictingUsageReplica"),
            (message, "conflictingMessageReplica"),
            (runtime, "activityIdentityUnavailable"),
            (meta, "conflictingSessionMetadata"),
        ] {
            if affected {
                entry.status = "partial".into();
                if !entry.reasons.iter().any(|r| r == reason) {
                    entry.reasons.push(reason.into());
                }
            }
        }
    }
}
