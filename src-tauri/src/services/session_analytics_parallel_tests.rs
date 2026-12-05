use super::*;

type Specs = Vec<(String, String, Option<String>, Option<i64>, Option<String>)>;
type ThreadProbe = Arc<Mutex<std::collections::HashSet<std::thread::ThreadId>>>;
struct Restore {
    workers: Option<usize>,
    probe: Option<ThreadProbe>,
}
impl Drop for Restore {
    fn drop(&mut self) {
        ROW_WORKER_OVERRIDE.set(self.workers);
        ROW_DECODE_THREADS.with(|p| {
            p.replace(self.probe.take());
        });
    }
}
fn measured<R>(workers: usize, run: impl FnOnce() -> R) -> (R, usize, usize) {
    let probe = Arc::new(Mutex::new(std::collections::HashSet::new()));
    let guard = Restore {
        workers: ROW_WORKER_OVERRIDE.replace(Some(workers)),
        probe: ROW_DECODE_THREADS.with(|p| p.replace(Some(Arc::clone(&probe)))),
    };
    reset_query_decode_count();
    let value = run();
    let count = query_decode_count();
    let threads = probe.lock().unwrap().len();
    drop(guard);
    (value, count, threads)
}
fn canonical(n: usize) -> String {
    let mut value = empty_entry(n as i64);
    value.status = "ok".into();
    serde_json::json!({"formatVersion":1,"parts":{"analytics":{"revision":format!("rev-{n}"),"value":value}}}).to_string()
}
fn specs() -> Specs {
    let providers = [
        "claude",
        "codex",
        "gemini",
        "opencode",
        "pi",
        "workbuddy",
        "dsh",
        "openclaw",
        "hermes",
    ];
    let mut values: Specs = (0..18)
        .map(|n| {
            (
                format!("source-{n}"),
                providers[n % providers.len()].into(),
                Some(format!("stamp-{n}")),
                Some(1),
                Some(canonical(n)),
            )
        })
        .collect();
    for (n, raw) in [
        None,
        Some(String::new()),
        Some(canonical(20).replacen(
            "\"formatVersion\":1",
            "\"formatVersion\":0,\"formatVersion\":1",
            1,
        )),
        Some(canonical(21).replacen("\"parts\":", "\"future\":1e400,\"parts\":", 1)),
        Some(canonical(22).replacen(
            "\"parts\":",
            "\"future\":{\"\\u0024serde_json::private::RawValue\":\"1e400\"},\"parts\":",
            1,
        )),
        Some(serde_json::to_string(&empty_entry(1)).unwrap()),
    ]
    .into_iter()
    .enumerate()
    {
        values.push((format!("edge-{n}"), "claude".into(), None, None, raw));
    }
    values
}
fn rows(specs: &Specs) -> Vec<RawRow> {
    specs
        .iter()
        .map(|(path, provider, stamp, version, raw)| {
            RawRow::new(
                path.clone(),
                provider.clone(),
                stamp.clone(),
                *version,
                raw.clone(),
            )
        })
        .collect()
}

#[test]
fn independent_canonical_rows_use_two_actual_decoder_threads() {
    let specs: Specs = (0..4)
        .map(|n| {
            (
                format!("source-{n}"),
                "claude".into(),
                None,
                None,
                Some(canonical(n)),
            )
        })
        .collect();
    let mut raw = rows(&specs);
    let (proof, count, threads) = measured(2, || semantic_proof(&mut raw, &[], &None, false, None));
    assert_eq!(proof.unwrap().rows.len(), 4);
    assert_eq!(
        count, 4,
        "count the actual Entry decoder, including child work"
    );
    assert!(raw.iter().all(|r| r.projected.is_some()));
    assert_eq!(
        threads, 2,
        "large independent row work must use the bounded second decoder"
    );
}

#[test]
fn serial_and_parallel_rows_keep_proof_offsets_full_output_and_exact_receipt() {
    let base = specs();
    let mut previous_cases = vec![base.clone(), base[..4].to_vec()];
    let mut longer = base.clone();
    longer.extend(base[..3].iter().cloned());
    previous_cases.push(longer);
    for previous_specs in previous_cases {
        let mut old = rows(&previous_specs);
        let previous = measured(1, || semantic_proof(&mut old, &[], &None, false, None))
            .0
            .unwrap();
        for variant in 0..8 {
            let mut current = base.clone();
            match variant {
                1 => {
                    current.remove(0);
                }
                2 => {
                    current.remove(current.len() / 2);
                }
                3 => {
                    current.insert(
                        0,
                        (
                            "insert-first".into(),
                            "claude".into(),
                            None,
                            None,
                            Some(canonical(999)),
                        ),
                    );
                }
                4 => {
                    current.insert(
                        current.len() / 2,
                        (
                            "insert-mid".into(),
                            "codex".into(),
                            Some(String::new()),
                            Some(0),
                            Some(canonical(1000)),
                        ),
                    );
                }
                5 => current.rotate_left(3),
                6 => current.reverse(),
                7 => {
                    let mut same = current[1].clone();
                    same.0 = "duplicate-bytes-new-path".into();
                    current.push(same);
                }
                _ => {}
            }
            let evaluate = |workers| {
                let mut raw = rows(&current);
                measured(workers, || {
                    let proof = if workers == 1 {
                        reference_semantic_proof(
                            &mut raw,
                            &[],
                            &Some("epoch".into()),
                            true,
                            Some(&previous),
                        )
                        .unwrap()
                    } else {
                        semantic_proof(&mut raw, &[], &Some("epoch".into()), true, Some(&previous))
                            .unwrap()
                    };
                    if workers != 1 {
                        prepare_row_decodes(&mut raw).unwrap();
                    }
                    let output = input_from_rows(decode_rows(raw), vec![], Some("epoch".into()));
                    (proof, serde_json::to_value(output).unwrap())
                })
            };
            let ((serial, serial_output), serial_count, _) = evaluate(1);
            let ((parallel, parallel_output), parallel_count, _) = evaluate(2);
            assert_eq!(parallel.key, serial.key, "variant {variant}");
            assert_eq!(parallel.rows_key, serial.rows_key);
            assert_eq!(parallel.health_key, serial.health_key);
            assert_eq!(parallel.context_key, serial.context_key);
            assert_eq!(parallel.rows, serial.rows);
            assert_eq!(
                parallel_output, serial_output,
                "full input and exact raw-byte receipt variant {variant}"
            );
            assert_eq!(
                parallel_count, serial_count,
                "actual decode attempts variant {variant}"
            );
        }
    }
}

#[test]
fn identical_positive_proofs_do_not_decode_on_the_second_worker_path() {
    let data: Specs = (0..4)
        .map(|n| {
            (
                format!("source-{n}"),
                "claude".into(),
                None,
                None,
                Some(canonical(n)),
            )
        })
        .collect();
    let mut first = rows(&data);
    let previous = measured(1, || semantic_proof(&mut first, &[], &None, false, None))
        .0
        .unwrap();
    let mut second = rows(&data);
    let (proof, count, threads) = measured(2, || {
        semantic_proof(&mut second, &[], &None, false, Some(&previous))
    });
    assert_eq!(proof.unwrap().rows, previous.rows);
    assert_eq!(count, 0);
    assert_eq!(
        threads, 0,
        "no actual decoder runs for already checked bytes"
    );
}

#[test]
fn row_worker_policy_keeps_small_single_core_and_large_envelopes_serial() {
    let mut raw: Vec<_> = (0..64)
        .map(|n| {
            RawRow::new(
                format!("source-{n}"),
                "claude".into(),
                None,
                None,
                Some("x".repeat(128 * 1024)),
            )
        })
        .collect();
    assert_eq!(row_worker_limit_for(&raw, false, 1), 1);
    assert_eq!(row_worker_limit_for(&raw, false, 0), 1);
    assert_eq!(row_worker_limit_for(&raw, false, 8), 2);
    assert_eq!(row_worker_limit_for(&raw[..1], false, 8), 1);
    raw[0] = RawRow::new(
        "large".into(),
        "claude".into(),
        None,
        None,
        Some("x".repeat(source_cache::MAX_ENVELOPE_BYTES + 1)),
    );
    assert_eq!(row_worker_limit_for(&raw, false, 8), 1);
}

fn reference_semantic_proof(
    rows: &mut [RawRow],
    common: &[SourceHealth],
    epoch: &Option<String>,
    legacy_history: bool,
    previous: Option<&SemanticProof>,
) -> Result<SemanticProof, AppError> {
    let mut hash = Sha256::new();
    hash.update(b"analytics-semantic-rows-v1\0");
    hash.update((rows.len() as u64).to_be_bytes());
    let mut proofs = Vec::with_capacity(rows.len());
    for (n, row) in rows.iter_mut().enumerate() {
        let raw = row.raw.as_deref().unwrap_or_default();
        let digest = row.raw_digest();
        let old = previous.and_then(|proof| proof.rows.get(n));
        let proof = match old.filter(|proof| proof.raw == digest) {
            Some(proof) => proof.clone(),
            None => {
                let projected =
                    canonical_analytics_projection(raw, old.and_then(|proof| proof.analytics));
                let analytics = projected.as_ref().map(|(key, _)| *key);
                row.projected = projected.and_then(|(_, decoded)| decoded);
                RowProof {
                    raw: digest,
                    analytics,
                }
            }
        };
        for field in [&row.path, &row.provider] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field.as_bytes());
        }
        match proof.analytics {
            Some(key) => {
                hash.update([1]);
                hash.update(key);
            }
            None => {
                hash.update([0]);
                hash.update(projection_key(std::slice::from_ref(row), &[])?);
            }
        }
        proofs.push(proof);
    }
    let rows_key: [u8; 32] = hash.finalize().into();
    let health_key: [u8; 32] =
        Sha256::digest(serde_json::to_vec(common).map_err(|_| invalid("invalidSourceHealth"))?)
            .into();
    let context_key: [u8; 32] = Sha256::digest(
        serde_json::to_vec(&(epoch, legacy_history)).map_err(|_| invalid("invalidEpoch"))?,
    )
    .into();
    let mut hash = Sha256::new();
    hash.update(b"analytics-semantic-input-v1\0");
    for key in [rows_key, health_key, context_key] {
        hash.update(key);
    }
    Ok(SemanticProof {
        key: hash.finalize().into(),
        rows_key,
        health_key,
        context_key,
        rows: proofs,
    })
}

struct RestoreFault(RowWorkerFault);
impl Drop for RestoreFault {
    fn drop(&mut self) {
        ROW_WORKER_FAULT.set(self.0);
    }
}
fn faulted<T>(fault: RowWorkerFault, run: impl FnOnce() -> T) -> T {
    let _restore = RestoreFault(ROW_WORKER_FAULT.replace(fault));
    run()
}

#[test]
fn unavailable_second_thread_falls_back_to_the_complete_serial_result() {
    let data: Specs = (0..4)
        .map(|n| {
            (
                format!("source-{n}"),
                "claude".into(),
                None,
                None,
                Some(canonical(n)),
            )
        })
        .collect();
    let mut expected_rows = rows(&data);
    let expected = measured(1, || {
        reference_semantic_proof(&mut expected_rows, &[], &None, false, None)
    })
    .0
    .unwrap();
    let mut actual_rows = rows(&data);
    let (actual, count, threads) = measured(2, || {
        faulted(RowWorkerFault::Spawn, || {
            semantic_proof(&mut actual_rows, &[], &None, false, None)
        })
    });
    let actual = actual.unwrap();
    assert_eq!(actual.key, expected.key);
    assert_eq!(actual.rows, expected.rows);
    assert_eq!(count, 4);
    assert_eq!(threads, 1);
}

#[test]
fn missing_entries_use_two_real_decoder_threads_with_unchanged_full_output() {
    let data: Specs = (0..4)
        .map(|n| {
            (
                format!("source-{n}"),
                "claude".into(),
                None,
                None,
                Some(canonical(n)),
            )
        })
        .collect();
    let (expected, expected_count, _) = measured(1, || {
        serde_json::to_value(input_from_rows(decode_rows(rows(&data)), vec![], None)).unwrap()
    });
    let (actual, actual_count, threads) = measured(2, || {
        let mut raw = rows(&data);
        prepare_row_decodes(&mut raw).unwrap();
        serde_json::to_value(input_from_rows(decode_rows(raw), vec![], None)).unwrap()
    });
    assert_eq!(actual, expected);
    assert_eq!(actual_count, expected_count);
    assert_eq!(threads, 2);
}

#[test]
fn panics_join_both_sides_and_never_publish_a_partial_projection() {
    for fault in [RowWorkerFault::Worker, RowWorkerFault::Parent] {
        let db = Database::memory().unwrap();
        let conn = db.conn.lock().unwrap();
        let mut generation = empty_entry(1);
        generation.native_method = true;
        generation.status = "ok".into();
        generation.stamp = Some(
            json!({"epoch":source_cache::ledger_epoch_on(&conn).unwrap(),"methodVersion":super::super::codex_native::VERSION}),
        );
        source_cache::merge_on(
            &conn,
            rebuild::GENERATION_KEY,
            "codex",
            None,
            Part::Analytics,
            &None,
            Some(serde_json::to_value(generation).unwrap()),
        )
        .unwrap();
        for n in 0..4 {
            let mut value = empty_entry(n);
            value.status = "ok".into();
            source_cache::merge_on(
                &conn,
                &format!("source-{n}"),
                "claude",
                None,
                Part::Analytics,
                &None,
                Some(serde_json::to_value(value).unwrap()),
            )
            .unwrap();
        }
        let cache = ProjectionCache::default();
        let before = measured(1, || cache.read_on(&conn)).0.unwrap();
        let part = source_cache::read_on(&conn, "source-0", "claude").unwrap();
        let mut changed = empty_entry(999);
        changed.status = "ok".into();
        source_cache::merge_on(
            &conn,
            "source-0",
            "claude",
            None,
            Part::Analytics,
            &part.token(Part::Analytics),
            Some(serde_json::to_value(changed).unwrap()),
        )
        .unwrap();
        let result = measured(2, || faulted(fault, || cache.read_on(&conn))).0;
        assert!(result.is_err());
        assert!(Arc::ptr_eq(
            &cache.slot.lock().unwrap().as_ref().unwrap().input,
            &before
        ));
        let after = measured(2, || cache.read_on(&conn)).0.unwrap();
        assert_ne!(after.snapshot_version, before.snapshot_version);
    }
}
