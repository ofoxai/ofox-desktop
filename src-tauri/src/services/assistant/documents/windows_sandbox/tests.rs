//! These tests must run on native Windows. A macOS compilation is not evidence
//! that a lowbox token, image policy, ACL, or Job is enforced.
use super::*;

mod module_load;
mod office_load;

#[test]
#[serial_test::serial]
fn cold_runtime_cache_keeps_peak_memory_bounded() {
    let temporary = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "services::assistant::documents::windows_sandbox::tests::cold_runtime_cache_memory_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("TMP", temporary.path())
        .env("TEMP", temporary.path())
        .env("OFOX_COLD_MEMORY_TEMP", temporary.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "isolated native memory regression failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("OFOX_COLD_CACHE_MEMORY_OK"));
}

// A fresh process makes the native peak-commit counter independent of all
// other unit tests. Its only large input is a newly created synthetic file.
#[test]
#[ignore = "invoked in an isolated process by the bounded-memory regression"]
#[serial_test::serial]
fn cold_runtime_cache_memory_child() {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};

    let sandbox = crate::test_sandbox::sandbox();
    let private_temp = std::env::temp_dir().canonicalize().unwrap();
    assert_eq!(
        private_temp,
        PathBuf::from(std::env::var_os("OFOX_COLD_MEMORY_TEMP").unwrap())
            .canonicalize()
            .unwrap()
    );
    assert!(sandbox
        .home()
        .canonicalize()
        .unwrap()
        .starts_with(&private_temp));
    let public = sandbox.home().join("synthetic-public-runtime");
    fs::create_dir(&public).unwrap();
    let resource = public.join(format!("resource-{}", uuid::Uuid::new_v4()));
    let mut file = File::create(&resource).unwrap();
    let chunk = [0u8; 64 * 1024];
    for _ in 0..(384 * 1024 / 64) {
        file.write_all(&chunk).unwrap();
    }
    drop(file);
    let mut baseline = PROCESS_MEMORY_COUNTERS::default();
    unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut baseline,
            size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
        .unwrap();
    }
    let capability = RuntimeCapability::new().unwrap();
    let cached = cache_runtime(&public, &capability, &current_user().unwrap()).unwrap();
    assert!(cached
        .root
        .canonicalize()
        .unwrap()
        .starts_with(private_temp));
    assert_eq!(
        fs::metadata(cached.root.join(resource.file_name().unwrap()))
            .unwrap()
            .len(),
        384 * 1024 * 1024
    );
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
        .unwrap();
    }
    // Only this test's UUID-bearing content-addressed cache is removed.
    fs::remove_dir_all(&cached.root).unwrap();
    assert!(
        counters.PeakPagefileUsage.saturating_sub(baseline.PeakPagefileUsage) < 192 * 1024 * 1024,
        "COLD_CACHE_MEMORY_UNBOUNDED: peak committed bytes {}, baseline {}, for a 384 MiB synthetic runtime",
        counters.PeakPagefileUsage, baseline.PeakPagefileUsage
    );
    println!("OFOX_COLD_CACHE_MEMORY_OK");
}

fn runtime() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assistant-runtime/resources")
}

#[tokio::test]
#[serial_test::serial]
async fn document_lpac_proves_python_office_and_escape_denials() {
    assert_suspended_lpac_access_controls();
    let root = runtime();
    let office = root.join("engines/officecli/officecli.exe");
    // Comparisons and the debugger trace each run as their own opt-in step.
    probe_windows_document_engines(&root, &office)
        .await
        .expect("native Python + OfficeCLI and all LPAC negative probes must pass");
}

#[test]
fn document_svg_batch_stdin_is_finite_and_read_only() {
    let batch = SvgBatch::new("out.pptx", &[1, 2]).unwrap();
    let mut child_input = File::from(preview_stdin(&batch).unwrap());
    let mut bytes = Vec::new();
    child_input.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, batch.input());
    assert_eq!(child_input.read(&mut [0; 1]).unwrap(), 0);
    assert!(child_input.write_all(b"extra input").is_err());
}

#[tokio::test]
#[serial_test::serial]
async fn document_svg_batch_matches_single_pages_in_one_isolated_launch() {
    let root = runtime();
    ensure_windows_document_engine_ready(&root).await.unwrap();
    let task = tempfile::tempdir().unwrap();
    let home = task.path().join("home");
    fs::create_dir(&home).unwrap();
    let fixture =
        include_bytes!("../../../../../../assistant-runtime/test/fixtures/office/chinese.pptx");
    let source = task.path().join("out.pptx");
    fs::write(&source, fixture).unwrap();
    let before = RUN_SEQUENCE.load(Ordering::Acquire);
    let pictures = render_svg_batch(
        SvgBatch::new("out.pptx", &[2, 1]).unwrap(),
        task.path(),
        &home,
        &root,
        Duration::from_secs(60),
        None,
    )
    .await
    .unwrap()
    .expect("pinned engine must render both pages using MCP inside the LPAC");
    assert_eq!(RUN_SEQUENCE.load(Ordering::Acquire) - before, 1);
    assert_ne!(pictures[0], pictures[1]);
    for (page, svg) in ["2", "1"].into_iter().zip(pictures) {
        let one = run_windows_engine_limited(
            &root.join("engines/officecli/officecli.exe"),
            &["view", "out.pptx", "svg", "--start", page, "--end", page],
            task.path(),
            &home,
            &root,
            Duration::from_secs(60),
            super::super::runner::SVG_OUTPUT_LIMIT,
        )
        .await
        .unwrap();
        assert_eq!(one.status, Some(0));
        assert_eq!(
            one.stdout.trim().replace("\r\n", "\n"),
            svg.replace("\r\n", "\n")
        );
    }
    assert_eq!(fs::read(source).unwrap(), fixture);
}

#[tokio::test]
#[serial_test::serial]
async fn document_copyback_preserves_unchanged_inputs_and_publishes_changes() {
    let root = runtime();
    ensure_windows_document_engine_ready(&root).await.unwrap();
    let task = tempfile::tempdir().unwrap();
    let home = task.path().join("home");
    fs::create_dir(&home).unwrap();
    let unchanged = task.path().join("unchanged.txt");
    fs::write(&unchanged, b"original input").unwrap();
    let old = std::time::UNIX_EPOCH + Duration::from_secs(946684800);
    File::options()
        .write(true)
        .open(&unchanged)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(old))
        .unwrap();
    fs::write(task.path().join("changed.txt"), b"before").unwrap();
    fs::write(task.path().join("removed.txt"), b"keep host copy").unwrap();
    fs::write(home.join("private.txt"), b"host home").unwrap();

    let output = run_windows_engine_limited(
        &root.join("node/node.exe"),
        &["-e", "const f=require('node:fs'); f.writeFileSync('changed.txt','after'); f.writeFileSync('new.txt','new output'); f.unlinkSync('removed.txt'); f.writeFileSync('home/private.txt','sandbox home');"],
        task.path(),
        &home,
        &root,
        Duration::from_secs(30),
        4096,
    )
    .await
    .unwrap();
    assert_eq!(output.status, Some(0));
    assert_eq!(fs::read(&unchanged).unwrap(), b"original input");
    assert_eq!(
        fs::metadata(&unchanged).unwrap().modified().unwrap(),
        old,
        "COPYBACK_UNCHANGED_INPUT_REWRITTEN: an unchanged input must retain its host file"
    );
    assert_eq!(fs::read(task.path().join("changed.txt")).unwrap(), b"after");
    assert_eq!(
        fs::read(task.path().join("new.txt")).unwrap(),
        b"new output"
    );
    assert_eq!(
        fs::read(task.path().join("removed.txt")).unwrap(),
        b"keep host copy"
    );
    assert_eq!(fs::read(home.join("private.txt")).unwrap(), b"host home");
}

#[tokio::test]
#[serial_test::serial]
async fn document_copyback_unchanged_inputs_preserve_host_changes_and_reject_aliases() {
    let root = runtime();
    ensure_windows_document_engine_ready(&root).await.unwrap();
    for case in [
        "edited",
        "removed",
        "parent-removed",
        "hardlink",
        "junction",
        "dangling-junction",
    ] {
        let task = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("target");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("input.txt"), b"outside sentinel").unwrap();
        let home = task.path().join("home");
        let parent = task.path().join("nested");
        let input = parent.join("input.txt");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&parent).unwrap();
        fs::write(&input, b"unchanged sandbox input").unwrap();
        let canonical = task.path().canonicalize().unwrap();
        let (reached, started) = std::sync::mpsc::sync_channel(1);
        let (resume, resumed) = std::sync::mpsc::sync_channel(1);
        COPYBACK_GATES
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .insert(
                canonical.clone(),
                Arc::new(CopybackGate {
                    point: CopybackPoint::Drained,
                    reached,
                    resume: Mutex::new(resumed),
                }),
            );
        let original = task.path().to_path_buf();
        let runtime = root.clone();
        let running = tokio::spawn(async move {
            run_windows_engine_limited(
                &runtime.join("node/node.exe"),
                &["-e", "0"],
                &original,
                &home,
                &runtime,
                Duration::from_secs(30),
                4096,
            )
            .await
        });
        tokio::task::spawn_blocking(move || started.recv_timeout(Duration::from_secs(60)))
            .await
            .unwrap()
            .expect("successful child must reach the copyback handshake");
        match case {
            "edited" => fs::write(&input, b"host edit after snapshot").unwrap(),
            "removed" => fs::remove_file(&input).unwrap(),
            "parent-removed" => {
                fs::remove_file(&input).unwrap();
                fs::remove_dir(&parent).unwrap();
            }
            "hardlink" => {
                fs::remove_file(&input).unwrap();
                fs::hard_link(target.join("input.txt"), &input).unwrap();
            }
            "junction" | "dangling-junction" => {
                fs::remove_file(&input).unwrap();
                fs::remove_dir(&parent).unwrap();
                let output = std::process::Command::new("cmd.exe")
                    .args(["/D", "/C", "mklink", "/J"])
                    .arg(&parent)
                    .arg(&target)
                    .output()
                    .unwrap();
                assert!(output.status.success(), "private junction fixture");
                if case == "dangling-junction" {
                    fs::remove_file(target.join("input.txt")).unwrap();
                    fs::remove_dir(&target).unwrap();
                }
            }
            _ => unreachable!(),
        }
        resume.send(()).unwrap();
        let result = running.await.unwrap();
        COPYBACK_GATES
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .remove(&canonical);
        match case {
            "edited" => {
                assert_eq!(result.unwrap().status, Some(0));
                assert_eq!(fs::read(&input).unwrap(), b"host edit after snapshot");
            }
            "removed" | "parent-removed" => {
                assert_eq!(result.unwrap().status, Some(0));
                assert!(
                    !input.exists(),
                    "unchanged sandbox input resurrected a host deletion"
                );
                if case == "parent-removed" {
                    assert!(
                        !parent.exists(),
                        "unchanged input recreated its host parent"
                    );
                }
            }
            "hardlink" | "junction" => {
                assert_eq!(result.unwrap_err(), UNSAFE_FILE, "unchanged {case} alias");
                assert_eq!(
                    fs::read(target.join("input.txt")).unwrap(),
                    b"outside sentinel"
                );
            }
            "dangling-junction" => {
                assert_eq!(result.unwrap_err(), UNSAFE_FILE, "dangling junction")
            }
            _ => unreachable!(),
        }
        if matches!(case, "junction" | "dangling-junction") {
            fs::remove_dir(&parent).unwrap();
        }
    }
}

/// The debugger receipt belongs only to this exact case, never to engine admission.
#[tokio::test]
#[serial_test::serial]
async fn document_observe_fixed_child_call() {
    if !child_call::requested() {
        return;
    }
    let root = runtime();
    let mut trace = ProbeTrace::new();
    trace.child_call = true;
    assert!(probe_inner(
        &root,
        &root.join("engines/officecli/officecli.exe"),
        &mut Vec::new(),
        &mut trace,
        None,
    )
    .await
    .is_err());
    let engine = trace.engine.expect("missing fixed Node result");
    assert_eq!(engine["status"], 1);
    assert_eq!(engine["timedOut"], false);
    assert_eq!(engine["nodeCheckpointBeforeStep"], 7);
    assert_eq!(engine["childSpawnResult"], "UNKNOWN");
    let worker = trace
        .observation
        .snapshot()
        .expect("missing worker observation");
    let evidence = &worker["evidence"];
    for field in ["taskCleanup", "profileCleanup"] {
        assert_eq!(evidence[field], true);
    }
    let verdict = evidence["childCallVerdict"]
        .as_str()
        .and_then(child_call::verdict)
        .expect("inconclusive child-call observation");
    eprintln!("OFOX_CHILD_CALL_V1 {verdict}");
}

/// Diagnostic-only A-B-A, run as its own step when explicitly requested. With
/// no candidate it does nothing. A candidate that changes a machine-wide ACL
/// refuses to run anywhere but a disposable GitHub Actions runner.
#[tokio::test]
#[serial_test::serial]
async fn document_startup_launch_comparison_when_requested() {
    let Some(candidate) = startup_comparison_protocol::requested(
        std::env::var("OFOX_DOCUMENT_STARTUP_COMPARISON")
            .ok()
            .as_deref(),
    ) else {
        return;
    };
    if candidate.plan().winsock_grant {
        assert_eq!(
            std::env::var("GITHUB_ACTIONS").as_deref(),
            Ok("true"),
            "machine-ACL candidates run only on disposable CI runners"
        );
    }
    let root = runtime();
    let receipt =
        tokio::task::spawn_blocking(move || startup_comparison::compare(&root, candidate))
            .await
            .unwrap();
    eprintln!("OFOX_STARTUP_COMPARISON_V1 {receipt}");
    assert_eq!(receipt["status"], "supports-candidate");
}

/// Diagnostic-only CDB trace of the fixed first Node, run as its own step only
/// when the controller hands over its private root; otherwise a no-op. The
/// traced launch changes a machine ACL, so it runs only on disposable runners,
/// and this test fails unless that ACL was proven restored.
#[tokio::test]
#[serial_test::serial]
async fn document_startup_trace_when_requested() {
    if std::env::var_os(cdb::ENV_ROOT).is_none() {
        return;
    }
    assert_eq!(
        std::env::var("GITHUB_ACTIONS").as_deref(),
        Ok("true"),
        "the traced launch changes a machine ACL; disposable CI runners only"
    );
    let root = runtime();
    let office = root.join("engines/officecli/officecli.exe");
    let error = probe_windows_document_engines(&root, &office)
        .await
        .expect_err("a debugger trace never admits engines");
    eprintln!("OFOX_STARTUP_TRACE_V1 {error}");
    let detail: serde_json::Value =
        serde_json::from_str(error.split_once(":probe ").expect("fixed probe failure").1)
            .expect("fixed probe evidence");
    let diagnostic = &detail["worker"]["evidence"]["loaderDiagnostic"];
    assert_eq!(
        diagnostic["launchProfile"],
        "detached_runtime_only_winsock_grant"
    );
    assert_eq!(diagnostic["winsockGrantApplied"], true);
    assert_eq!(diagnostic["winsockGrantRestored"], true);
    // The complete debugger proof: configured, held 1/paired 2 before attach
    // and after continue, released only by the original Host Resume, closed.
    let before = diagnostic["beforeFlags"].as_u64().expect("gflag before");
    assert_eq!(diagnostic["diagnosticOnly"], true);
    assert_eq!(diagnostic["configConfirmed"], true);
    assert_eq!(diagnostic["afterFlags"].as_u64(), Some(before | 2));
    for (field, value) in [
        ("preAttachSuspendPrevious", 1),
        ("preAttachPairedResumePrevious", 2),
        ("suspendPrevious", 1),
        ("pairedResumePrevious", 2),
        ("hostResumePrevious", 1),
    ] {
        assert_eq!(diagnostic[field], value, "{field}");
    }
    assert_eq!(diagnostic["debuggerClosed"], true);
}

#[test]
#[serial_test::serial]
fn document_lpac_verifier_rejects_real_ordinary_appcontainer_before_resume() {
    assert_suspended_lpac_access_controls();
}

// Both callers already hold the default serial lock. Do not annotate this
// helper or call another serial test: nested locks would deadlock the gate.
fn assert_suspended_lpac_access_controls() {
    let cap = RuntimeCapability::new().unwrap();
    let user = current_user().unwrap();
    // This fixed Windows image is never resumed. Token controls run before
    // expensive runtime hashing; bundled engine behavior is proved afterward.
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    assert!(system.is_absolute());
    let exe = system.join("System32").join("cmd.exe");
    let mut profile = Profile::new(&cap).unwrap();
    profile.make_low_profile().unwrap();
    let mut task = task_directory(&user, profile.sid.0).unwrap();
    let home = task.0.join("home");
    fs::create_dir(&home).unwrap();
    let marker = task.0.join("must-not-run");
    for (policy, lpac) in [
        (ContainerPolicy::Lpac, true),
        (ContainerPolicy::OrdinaryAppContainer, false),
    ] {
        let mut trace = ProbeTrace::new();
        trace.engine(ProbeStage::NodeIsolation);
        let observation = trace.observation.clone();
        let child = create_suspended(
            &exe,
            &["/D".into(), "/C".into(), "echo bad>must-not-run".into()],
            &task.0,
            &home,
            &profile,
            &cap,
            policy,
            &observation,
        )
        .unwrap_or_else(|error| {
            observation.failed();
            panic!(
                "SUSPENDED_CONTROL_CREATE lpac={lpac}: {}",
                trace.failure(&error, &[])
            );
        });
        let verified = verify_token(
            raw(&child.process.process),
            profile.sid.0,
            cap.sid,
            &observation,
        );
        if verified.is_err() {
            observation.failed();
        }
        let report = observation.snapshot().unwrap();
        let diagnostic = verified
            .as_ref()
            .err()
            .map(|error| trace.failure(error, &[]));
        if lpac {
            assert!(
                verified.is_ok(),
                "actual suspended LPAC must pass the complete production verifier: diagnostic={diagnostic:?}; report={report}"
            );
            runtime_snapshot::tests::assert_spool_lpac_denied(raw(&child.process.process));
        } else {
            assert!(
                verified.as_ref().err().is_some_and(|error| error == UNAVAILABLE),
                "ordinary AC must receive the expected production refusal: accepted={}; diagnostic={diagnostic:?}; report={report}",
                verified.is_ok()
            );
        }
        let evidence = &report["evidence"];
        assert_eq!(evidence["appContainer"], 1);
        assert_eq!(evidence["packageMatches"], true);
        // Production: exactly the private runtime capability plus registryRead.
        assert_eq!(evidence["capabilityGroups"], 2);
        assert_eq!(evidence["capabilityMatches"], true);
        assert!(evidence["integrityRid"].as_u64().unwrap() <= 4096);
        assert_eq!(evidence["childPolicy"].as_u64().unwrap() & 1, 1);
        assert_eq!(evidence["imagePolicy"].as_u64().unwrap() & 3, 3);
        assert!(
            evidence["lessPrivileged"].is_null(),
            "AccessCheck proof must not impersonate a class46 gate result"
        );
        assert!(evidence["resumeResult"].is_null());
        assert_eq!(evidence["lpacAccessProof"]["matched"], lpac);
        let checks = evidence["lpacAccessProof"]["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 4);
        for (check, (case, granted)) in checks.iter().zip([
            ("world_only", false),
            ("all_application_packages", !lpac),
            ("runtime_capability", true),
            ("foreign_capability", false),
        ]) {
            assert_eq!(check["case"], case);
            assert_eq!(check["apiSuccess"], true);
            assert_eq!(check["privilegeCount"], 0);
            assert!(valid_specific_privilege_output(
                check["returnedPrivilegeBytes"].as_u64().unwrap() as u32,
                0
            ));
            assert_eq!(check["accessStatus"], granted);
            assert_eq!(check["grantedAccess"], u32::from(granted));
        }
        // The registry gate runs only after the LPAC matrix matched: the HKLM
        // root and the Winsock catalog must be readable; the user's keys are
        // measured (readable under registryRead is the accepted residual risk).
        let registry = evidence["registryIsolation"].as_array().unwrap();
        if lpac {
            let keys: Vec<_> = registry.iter().map(|row| row["key"].clone()).collect();
            assert_eq!(
                keys,
                [
                    "machine_root",
                    "winsock_catalog",
                    "user_environment",
                    "user_software"
                ]
            );
            for row in registry {
                assert_eq!(row["opened"], true);
                assert_eq!(row["descriptorRead"], true);
                assert_eq!(row["accessChecked"], true);
                assert!(row["readGranted"].is_boolean());
            }
            assert_eq!(registry[0]["readGranted"], true);
            assert_eq!(registry[1]["readGranted"], true);
        } else {
            assert!(registry.is_empty());
        }
        assert!(!marker.exists(), "suspended control must never execute");
        unsafe {
            win(TerminateJobObject(raw(&child.process.job), 1)).unwrap();
            assert_eq!(
                WaitForSingleObject(raw(&child.process.process), 5000),
                WAIT_OBJECT_0
            );
        }
        drop(child);
        assert!(
            !marker.exists(),
            "rejected ordinary AC must never be resumed"
        );
    }
    task.dispose().unwrap();
    profile.dispose().unwrap();
}

/// The gate's decision table, independent of any machine's ACLs.
#[test]
fn registry_scope_admits_measured_user_reads_only_with_registry_read() {
    use RegistryScope::{RegistryRead, RuntimeOnly};
    let pairs = [[false, false], [true, false], [false, true], [true, true]];
    // Production: HKLM root and catalog both readable; user keys never decide.
    for machine in pairs {
        for user in pairs {
            assert_eq!(
                registry_scope_admits(RegistryRead, machine, user),
                machine == [true, true]
            );
        }
    }
    // Runtime-only test tokens: HKLM root and user keys stay denied; the
    // catalog exactly as granted.
    for winsock_readable in [false, true] {
        let scope = RuntimeOnly { winsock_readable };
        for machine in pairs {
            for user in pairs {
                assert_eq!(
                    registry_scope_admits(scope, machine, user),
                    machine == [false, winsock_readable] && user == [false, false]
                );
            }
        }
    }
}

/// The scope must match the expected capability set before any system call.
#[test]
fn verify_token_entries_refuses_a_scope_that_does_not_match_the_set() {
    let cap = RuntimeCapability::new().unwrap();
    let registry_read =
        RuntimeCapability::derive(REGISTRY_READ_CAPABILITY, &Observer::default()).unwrap();
    let runtime_only = [cap.entry()];
    let production = [cap.entry(), registry_read.entry()];
    let stage = |expected: &[SID_AND_ATTRIBUTES], scope| {
        let observation = Observer::fixed_probe();
        let result = verify_token_entries(
            HANDLE::default(),
            cap.sid,
            cap.sid,
            expected,
            scope,
            &observation,
        );
        assert!(result.is_err());
        observation.snapshot().unwrap()["stage"].clone()
    };
    let runtime_scope = RegistryScope::RuntimeOnly {
        winsock_readable: false,
    };
    // Mismatched: refused before the token is opened.
    assert_ne!(
        stage(&runtime_only, RegistryScope::RegistryRead),
        "token_open"
    );
    assert_ne!(stage(&production, runtime_scope), "token_open");
    // Matched: proceeds to open the (invalid) process token and fails there.
    assert_eq!(
        stage(&production, RegistryScope::RegistryRead),
        "token_open"
    );
    assert_eq!(stage(&runtime_only, runtime_scope), "token_open");
}

/// The registry scope is measured on actual suspended tokens before any engine
/// runs. With registryRead the Winsock catalog is readable and the production
/// verifier accepts; the HKCU reads it adds are counted (the accepted residual
/// risk) but it adds no write right anywhere in HKCU. The runtime-only token
/// reads none of the fixed keys.
#[test]
#[serial_test::serial]
fn document_registry_scope_is_measured_and_adds_no_write_rights() {
    let cap = RuntimeCapability::new().unwrap();
    let user = current_user().unwrap();
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    let exe = system.join("System32").join("cmd.exe");
    let mut profile = Profile::new(&cap).unwrap();
    profile.make_low_profile().unwrap();
    let mut task = task_directory(&user, profile.sid.0).unwrap();
    let home = task.0.join("home");
    fs::create_dir(&home).unwrap();
    let marker = task.0.join("must-not-run");
    // Never resumed: only each suspended child's actual token is examined.
    let suspended_token = |caps: &ProcessCapabilities<'_>| {
        let observation = Observer::fixed_probe();
        let child = create_suspended_capabilities(
            &exe,
            &["/D".into(), "/C".into(), "echo bad>must-not-run".into()],
            &task.0,
            &home,
            &profile,
            caps,
            ContainerPolicy::Lpac,
            ConsoleMode::Detached,
            &observation,
            None,
        )
        .unwrap();
        // The production verifier accepts only the production set.
        let verified = verify_token(
            raw(&child.process.process),
            profile.sid.0,
            cap.sid,
            &observation,
        );
        let mut token = HANDLE::default();
        unsafe {
            win(OpenProcessToken(
                raw(&child.process.process),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut token,
            ))
            .unwrap();
        }
        let token = handle(token);
        let duplicate = access_impersonation_token(raw(&token), &observation).unwrap();
        unsafe {
            win(TerminateJobObject(raw(&child.process.job), 1)).unwrap();
            assert_eq!(
                WaitForSingleObject(raw(&child.process.process), 5000),
                WAIT_OBJECT_0
            );
        }
        drop(child);
        (verified.is_ok(), token, duplicate)
    };
    let (production_verified, production_primary, production) =
        suspended_token(&ProcessCapabilities::production(&cap).unwrap());
    let (runtime_verified, runtime_primary, runtime_only) =
        suspended_token(&ProcessCapabilities::runtime_only(&cap));
    // Each token passes only the scope it actually has.
    let gate = |token: &OwnedHandle, scope| {
        verify_lpac_access(raw(token), cap.sid, scope, &Observer::fixed_probe()).is_ok()
    };
    let runtime_scope = RegistryScope::RuntimeOnly {
        winsock_readable: false,
    };
    let gates = [
        gate(&production_primary, RegistryScope::RegistryRead),
        gate(&production_primary, runtime_scope),
        gate(&runtime_primary, runtime_scope),
        gate(&runtime_primary, RegistryScope::RegistryRead),
    ];
    let keys = [
        RegistryKey::MachineRoot,
        RegistryKey::WinsockCatalog,
        RegistryKey::UserEnvironment,
        RegistryKey::UserSoftware,
    ];
    let observation = Observer::fixed_probe();
    let reads = |token: &OwnedHandle| {
        keys.map(|key| registry_read_granted(raw(token), key, &observation).unwrap())
    };
    let (production_reads, runtime_reads) = (reads(&production), reads(&runtime_only));
    let scan = scan_user_hive([raw(&production), raw(&runtime_only)]);
    assert!(
        !marker.exists(),
        "suspended registry controls must never execute"
    );
    task.dispose().unwrap();
    profile.dispose().unwrap();
    // Every observation is logged before any assertion, as closed-set values
    // and counts only, so a failure still reports both tokens and the walk.
    eprintln!(
        "OFOX_REGISTRY_ISOLATION_V1 {}",
        serde_json::json!({
            "keys": ["machine_root", "winsock_catalog", "user_environment", "user_software"],
            "production": production_reads,
            "runtimeOnly": runtime_reads,
            "productionVerified": production_verified,
            "runtimeOnlyVerified": runtime_verified,
            "gates": gates,
            "scan": {
                "visited": scan.visited,
                "vanished": scan.vanished,
                "hostUnopenable": scan.host_unopenable,
                "enumerationStopped": scan.enumeration_stopped,
                "checkErrors": scan.check_errors,
                "readableByRuntimeOnly": scan.readable_by_runtime_only,
                "readableByProduction": scan.readable_by_production,
                "addedByRegistryRead": scan.added_by_registry_read,
                "writableByRuntimeOnly": scan.writable_by_runtime_only,
                "writableByProduction": scan.writable_by_production,
                "writeAddedByRegistryRead": scan.write_added_by_registry_read,
            },
        })
    );
    assert_eq!(
        gates,
        [true, false, true, false],
        "registry gate expectations"
    );
    assert!(production_verified, "production set must pass verify_token");
    assert!(!runtime_verified, "runtime-only set must fail verify_token");
    assert!(
        production_reads[0] && production_reads[1],
        "registryRead must open the HKLM root and the Winsock catalog"
    );
    assert_eq!(
        runtime_reads,
        [false, false, false, false],
        "runtime-only control"
    );
    assert!(scan.visited >= 100, "HKCU walk too small: {scan:?}");
    assert_eq!(
        scan.check_errors, 0,
        "HKCU keys without a decision: {scan:?}"
    );
    // Native runs 44221172203..44231498872: 3510 keys; runtime-only reads 4
    // (its own AppContainer keys), production 1802. Reads are the accepted
    // risk; registryRead must still add no write right anywhere.
    assert_eq!(
        scan.write_added_by_registry_read, 0,
        "registryRead added an HKCU write right: {scan:?}"
    );
}

/// KEY_SET_VALUE | KEY_CREATE_SUB_KEY | KEY_CREATE_LINK | DELETE | WRITE_DAC |
/// WRITE_OWNER: any right that changes a key, its values or its security.
const REGISTRY_WRITE_BITS: u32 = 0x0002 | 0x0004 | 0x0020 | 0x0001_0000 | 0x0004_0000 | 0x0008_0000;

/// Counts only; no key name, path or value is recorded.
#[derive(Debug, Default)]
struct HiveScan {
    visited: usize,
    vanished: usize,
    host_unopenable: usize,
    enumeration_stopped: usize,
    check_errors: usize,
    readable_by_runtime_only: usize,
    readable_by_production: usize,
    added_by_registry_read: usize,
    writable_by_runtime_only: usize,
    writable_by_production: usize,
    write_added_by_registry_read: usize,
}

/// Walks the whole current-user hive and compares, key by key, the read and
/// write rights of [production token, runtime-only token]. Bounded: exceeding
/// the key limit is a test failure rather than silently partial evidence.
fn scan_user_hive(tokens: [HANDLE; 2]) -> HiveScan {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    const KEY_LIMIT: usize = 300_000;
    const KEY_QUERY_VALUE: u32 = 0x0001;
    const KEY_ENUMERATE_SUB_KEYS: u32 = 0x0008;
    // RegQueryInfoKey (the vanished-key check) needs KEY_QUERY_VALUE; run
    // 44133006077 counted 12 of 13 keys as vanished without it.
    let flags = REGISTRY_READ_CONTROL | KEY_QUERY_VALUE | KEY_ENUMERATE_SUB_KEYS;
    let mut scan = HiveScan::default();
    let root = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("", flags)
        .unwrap();
    let mut pending = vec![root];
    while let Some(key) = pending.pop() {
        scan.visited += 1;
        assert!(scan.visited <= KEY_LIMIT, "HKCU walk exceeded its bound");
        // A key deleted while queued is not evidence either way.
        if key.query_info().is_err() {
            scan.vanished += 1;
            continue;
        }
        let handle = HANDLE(key.raw_handle() as _);
        let decide = |token| {
            let mut record = RegistryAccess {
                key: RegistryKey::UserSoftware,
                opened: true,
                descriptor_read: false,
                access_checked: false,
                read_granted: None,
            };
            registry_key_access(handle, token, &mut record)
        };
        match (decide(tokens[0]), decide(tokens[1])) {
            // Any right registryRead adds counts, bit by bit.
            (Ok(production), Ok(runtime_only)) => {
                let (read, write) = (REGISTRY_READ_BITS, REGISTRY_WRITE_BITS);
                scan.readable_by_runtime_only += usize::from(runtime_only & read != 0);
                scan.readable_by_production += usize::from(production & read != 0);
                if production & !runtime_only & read != 0 {
                    scan.added_by_registry_read += 1;
                }
                scan.writable_by_runtime_only += usize::from(runtime_only & write != 0);
                scan.writable_by_production += usize::from(production & write != 0);
                if production & !runtime_only & write != 0 {
                    scan.write_added_by_registry_read += 1;
                }
            }
            _ => scan.check_errors += 1,
        }
        // winreg keeps advancing past errors (e.g. ERROR_KEY_DELETED); stop at
        // the first one instead of iterating the whole index space.
        for name in key.enum_keys() {
            let Ok(name) = name else {
                scan.enumeration_stopped += 1;
                break;
            };
            match key.open_subkey_with_flags(name, flags) {
                Ok(child) => pending.push(child),
                Err(_) => scan.host_unopenable += 1,
            }
        }
    }
    scan
}

#[test]
fn document_lpac_accesscheck_api_error_is_never_a_denial() {
    let mut primary = HANDLE::default();
    unsafe {
        win(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE,
            &mut primary,
        ))
        .unwrap();
    }
    let primary = handle(primary);
    let observation = Observer::fixed_probe();
    let duplicate = access_impersonation_token(raw(&primary), &observation).unwrap();
    // AccessCheck explicitly requires both owner and group in the descriptor.
    // A malformed descriptor must fail the API, never become a valid deny.
    assert!(check_specific_access(
        raw(&duplicate),
        "D:P(A;;0x1;;;WD)",
        AccessCase::WorldOnly,
        &observation,
    )
    .is_err());
    let report = observation.snapshot().unwrap();
    let result = &report["evidence"]["lpacAccessProof"]["checks"][0];
    assert_eq!(result["apiSuccess"], false);
    assert!(result["status"].as_u64().unwrap() != 0);
    assert!(result["accessStatus"].is_null());
    assert!(result["grantedAccess"].is_null());
    assert!(result["returnedPrivilegeBytes"].is_null());
    assert!(result["privilegeCount"].is_null());
    assert!(report["evidence"]["lpacAccessProof"]["matched"].is_null());
    // The same helper must grant the ordinary user side on a valid SD. Its
    // result is not sufficient for LPAC: the real paired test covers that gate.
    assert_eq!(
        check_specific_access(
            raw(&duplicate),
            "O:SYG:SYD:P(A;;0x1;;;WD)",
            AccessCase::WorldOnly,
            &Observer::default(),
        )
        .unwrap(),
        AccessVerdict {
            allowed: true,
            granted: 1
        }
    );
}

#[test]
fn document_lpac_access_matrix_rejects_missing_positive_or_extra_grants() {
    let deny = AccessVerdict {
        allowed: false,
        granted: 0,
    };
    let grant = AccessVerdict {
        allowed: true,
        granted: 1,
    };
    assert!(lpac_access_matches(&[deny, deny, grant, deny]));
    for unsafe_matrix in [
        [deny; 4],                  // Bad SD / all-deny cannot prove LPAC.
        [grant; 4],                 // An unrestricted host token cannot prove LPAC.
        [deny, grant, grant, deny], // The actual ordinary-AC negative control.
        [deny, deny, grant, grant], // An unrelated capability must stay denied.
        [
            deny,
            deny,
            AccessVerdict {
                allowed: true,
                granted: 3,
            },
            deny,
        ],
        [
            AccessVerdict {
                allowed: false,
                granted: 1,
            },
            deny,
            grant,
            deny,
        ],
    ] {
        assert!(!lpac_access_matches(&unsafe_matrix));
    }
}

#[test]
fn document_lpac_accesscheck_rejects_unknown_privilege_output() {
    let header = std::mem::offset_of!(PRIVILEGE_SET, Privilege) as u32;
    let capacity = size_of::<PRIVILEGE_SET>() as u32;
    assert!(valid_specific_privilege_output(header, 0));
    assert!(valid_specific_privilege_output(capacity, 0));
    for (bytes, count) in [
        (0, 0),
        (header - 1, 0),
        (capacity + 1, 0),
        (capacity, 1),
        (capacity, u32::MAX),
    ] {
        assert!(!valid_specific_privilege_output(bytes, count));
    }
}

#[tokio::test]
#[serial_test::serial]
async fn document_lpac_keeps_source_inputs_and_cannot_modify_runtime() {
    let root = runtime();
    ensure_windows_document_engine_ready(&root).await.unwrap();
    let task = tempfile::tempdir().unwrap();
    let home = task.path().join("home");
    fs::create_dir(&home).unwrap();
    fs::write(task.path().join("source.pptx"), b"frozen input").unwrap();
    let script = r#"
      const fs = require('node:fs');
      const assert = require('node:assert/strict');
      assert.equal(fs.readFileSync('source.pptx', 'utf8'), 'frozen input');
      assert.throws(() => fs.writeFileSync(process.execPath, 'changed'));
      fs.writeFileSync('receipt.txt', 'checked');
    "#;
    let out = run_windows_engine_limited(
        &root.join("node/node.exe"),
        &["-e", script],
        task.path(),
        &home,
        &root,
        Duration::from_secs(20),
        4096,
    )
    .await
    .unwrap();
    assert_eq!(out.status, Some(0), "{}", out.stderr);
    assert_eq!(
        fs::read(task.path().join("receipt.txt")).unwrap(),
        b"checked"
    );
    assert_eq!(
        fs::read(task.path().join("source.pptx")).unwrap(),
        b"frozen input"
    );
}

#[tokio::test]
#[serial_test::serial]
async fn document_lpac_timeout_prevents_late_writes_and_bounds_output() {
    let root = runtime();
    ensure_windows_document_engine_ready(&root).await.unwrap();
    let task = tempfile::tempdir().unwrap();
    let home = task.path().join("home");
    fs::create_dir(&home).unwrap();
    let out = run_windows_engine_limited(
        &root.join("node/node.exe"),
        &["-e", "process.stdout.write('x'.repeat(100000)); setTimeout(() => require('node:fs').writeFileSync('late', 'bad'), 4000);"],
        task.path(),
        &home,
        &root,
        Duration::from_secs(1),
        1024,
    )
    .await
    .unwrap();
    assert!(out.timed_out);
    assert!(out.stdout.len() <= 1024);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(!task.path().join("late").exists());
}

#[test]
fn document_output_rejects_hardlinks_and_reparse_points() {
    use std::os::windows::fs::symlink_dir;
    let root = tempfile::tempdir().unwrap();
    let task = root.path().join("task");
    let other = root.path().join("other");
    fs::create_dir(&task).unwrap();
    fs::create_dir(&other).unwrap();
    fs::write(other.join("secret"), b"outside").unwrap();
    fs::hard_link(other.join("secret"), task.join("linked")).unwrap();
    assert!(open_regular(&task, &task.join("linked"), 4096).is_err());
    // Junctions do not require developer mode or symlink privilege.
    let status = std::process::Command::new("cmd.exe")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(task.join("junction"))
        .arg(&other)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(open_regular(&task, &task.join("junction/secret"), 4096).is_err());
    // The apparent root itself can be reached through an earlier junction.
    // Checking only the final parent directory would accept this case.
    fs::create_dir(other.join("nested")).unwrap();
    fs::write(other.join("nested/secret"), b"outside nested").unwrap();
    assert!(open_regular(
        &task.join("junction/nested"),
        &task.join("junction/nested/secret"),
        4096
    )
    .is_err());
    assert!(publish_output(&task, Path::new("junction/new.txt"), b"must not escape").is_err());
    assert!(!other.join("new.txt").exists());
    // A junction whose target is still inside root must also be rejected.
    // In a verbatim path `/` would hide the junction inside one Normal
    // component; raw Win32 encoding must not reinterpret that after pinning.
    let inside = task.join("inside");
    fs::create_dir(&inside).unwrap();
    fs::write(inside.join("secret"), b"inside fixture").unwrap();
    let status = std::process::Command::new("cmd.exe")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(task.join("inside-junction"))
        .arg(&inside)
        .status()
        .unwrap();
    assert!(status.success());
    let verbatim = task.canonicalize().unwrap();
    let hidden_ancestor = PathBuf::from(format!(r"{}\inside-junction/secret", verbatim.display()));
    assert!(open_regular(&verbatim, &hidden_ancestor, 4096).is_err());
    if symlink_dir(&other, task.join("symlink")).is_ok() {
        assert!(open_regular(&task, &task.join("symlink/secret"), 4096).is_err());
    }
    assert_eq!(fs::read(other.join("secret")).unwrap(), b"outside");
}

#[test]
fn document_output_publishes_new_and_existing_files_by_parent_handle() {
    let root = tempfile::tempdir().unwrap();
    publish_output(root.path(), Path::new("a"), b"short name").unwrap();
    assert_eq!(fs::read(root.path().join("a")).unwrap(), b"short name");
    publish_output(root.path(), Path::new("nested/new.txt"), b"first").unwrap();
    assert_eq!(
        fs::read(root.path().join("nested/new.txt")).unwrap(),
        b"first"
    );
    publish_output(root.path(), Path::new("nested/new.txt"), b"second").unwrap();
    assert_eq!(
        fs::read(root.path().join("nested/new.txt")).unwrap(),
        b"second"
    );
}

#[test]
fn document_rename_rejects_pending_informational_and_failed_completion_statuses() {
    assert!(check_rename_completion(NTSTATUS(0), NTSTATUS(0)).is_ok());
    for other in [
        STATUS_PENDING,
        NTSTATUS(0x40000000),
        NTSTATUS(0xc000000d_u32 as i32),
    ] {
        assert!(check_rename_completion(other, NTSTATUS(0)).is_err());
        assert!(check_rename_completion(NTSTATUS(0), other).is_err());
    }
}

#[test]
fn document_long_unicode_paths_support_regular_reads_cache_and_atomic_publication() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("public resources 中文 日本語");
    let mut relative = PathBuf::new();
    for index in 0..5 {
        relative.push(format!("{index} 中文 空 格 {}", "n".repeat(45)));
    }
    relative.push("payload 中文 空 格.txt");
    let input = source.join(&relative);
    fs::create_dir_all(input.parent().unwrap()).unwrap();
    fs::write(&input, b"long path public fixture").unwrap();
    assert!(input.as_os_str().encode_wide().count() > 260);
    // std::fs creates this successfully using its own extended-path handling;
    // the raw Win32 no-reparse reader must address the very same object.
    let mut bytes = Vec::new();
    open_regular(&source, &input, 1024)
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, b"long path public fixture");
    let capability = RuntimeCapability::new().unwrap();
    let cached = cache_runtime(&source, &capability, &current_user().unwrap()).unwrap();
    assert_eq!(
        tree_digest_at(&source, 1024).unwrap(),
        tree_digest_at(&cached.root, 1024).unwrap()
    );
    let output = temp.path().join("document output 中文 空 格");
    fs::create_dir(&output).unwrap();
    publish_output(&output, &relative, b"first version").unwrap();
    publish_output(&output, &relative, b"replacement version").unwrap();
    assert_eq!(
        fs::read(output.join(&relative)).unwrap(),
        b"replacement version"
    );
}

#[test]
fn document_cache_requires_exact_specific_file_read_execute_acl() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("immutable-public-cache");
    let user = current_user().unwrap();
    let capability = RuntimeCapability::new().unwrap();
    let cap = sid_string(capability.sid).unwrap();
    let exact = format!(
        "{}(A;OICI;FRFX;;;{cap})S:(ML;OICI;NW;;;ME)",
        private_sddl(&user)
    );
    create_directory(&root, &exact).unwrap();
    let pinned = owned_directory(&root, &user).unwrap();
    verify_cache_acl(&pinned, &exact).unwrap();
    let write_allowed = format!(
        "{}(A;OICI;FRFXFW;;;{cap})S:(ML;OICI;NW;;;ME)",
        private_sddl(&user)
    );
    let unsafe_root = temp.path().join("unsafe-writable-public-cache");
    create_directory(&unsafe_root, &write_allowed).unwrap();
    let unsafe_pinned = owned_directory(&unsafe_root, &user).unwrap();
    assert!(verify_cache_acl(&unsafe_pinned, &exact).is_err());
    for (name, changed) in [
        ("low-label", exact.replace(";;;ME)", ";;;LW)")),
        ("unprotected", exact.replace("D:P", "D:")),
        ("wrong-capability", exact.replace(&cap, "S-1-1-0")),
        ("extra-ace", exact.replace("S:", "(A;OICI;FRFX;;;WD)S:")),
    ] {
        let altered = temp.path().join(name);
        create_directory(&altered, &changed).unwrap();
        let altered_pinned = owned_directory(&altered, &user).unwrap();
        assert!(
            verify_cache_acl(&altered_pinned, &exact).is_err(),
            "an actual {name} cache must fail the exact ACL contract"
        );
    }
}

#[test]
fn document_acl_comparison_ignores_only_sacl_auto_inherited_on_owned_copies() {
    use windows::Win32::Security::SE_DACL_AUTO_INHERITED;
    let exact = "D:P(A;OICI;FA;;;SY)(A;OICI;FRFX;;;S-1-15-3-1)S:(ML;OICI;NW;;;ME)";
    let expected = security_descriptor(exact).unwrap();
    let expected_key = descriptor_comparison_key(PSECURITY_DESCRIPTOR(expected.0)).unwrap();
    let sacl_ai = security_descriptor(&exact.replace("S:", "S:AI")).unwrap();
    let original = descriptor_diagnostic(PSECURITY_DESCRIPTOR(sacl_ai.0)).unwrap();
    assert!(descriptor_comparison_key(PSECURITY_DESCRIPTOR(sacl_ai.0)).unwrap() == expected_key);
    assert_eq!(
        descriptor_diagnostic(PSECURITY_DESCRIPTOR(sacl_ai.0)).unwrap(),
        original,
        "canonicalization must not mutate the original snapshot"
    );
    let dacl_ai = security_descriptor(&exact.replace("D:P", "D:PAI")).unwrap();
    let dacl_key = descriptor_comparison_key(PSECURITY_DESCRIPTOR(dacl_ai.0)).unwrap();
    assert_eq!(dacl_key.0 ^ expected_key.0, SE_DACL_AUTO_INHERITED.0);
    assert!(
        dacl_key != expected_key,
        "DACL auto-inheritance is not normalized"
    );
    for changed in [
        exact.replace(";;;ME)", ";;;LW)"),
        exact.replace("D:P", "D:"),
        exact.replace("FRFX", "FRFXFW"),
        exact.replace("S-1-15-3-1", "S-1-15-3-2"),
        exact.replace("S:", "(A;OICI;FRFX;;;WD)S:"),
        exact.split("S:").next().unwrap().to_owned(),
    ] {
        let actual = security_descriptor(&changed).unwrap();
        assert!(
            descriptor_comparison_key(PSECURITY_DESCRIPTOR(actual.0)).unwrap() != expected_key,
            "permissions, identity, protection and label differences must remain exact"
        );
    }
}

#[test]
fn document_acl_diagnostics_keep_rights_and_flags_without_account_sid_values() {
    let text = "D:PAI(A;OICI;FRFX;;;S-1-5-21-111111-222222-333333-1001)S:AI(ML;OICI;NW;;;ME)";
    let shape = descriptor_shape(text);
    assert_eq!(shape["aces"][0]["rights"], "FRFX");
    assert_eq!(shape["aces"][0]["flags"], "OICI");
    assert_eq!(shape["aces"][0]["identityClass"]["kind"], "nt_account");
    assert_eq!(shape["aces"][1]["identityClass"]["wellKnownAlias"], "ME");
    let encoded = shape.to_string();
    for private in ["111111", "222222", "333333", "1001", "S-1-5-21-"] {
        assert!(!encoded.contains(private));
    }
}

#[test]
fn native_child_result_requires_one_known_receipt() {
    let receipt = |value| format!("OFOX_LPAC_NATIVE_CHILD_RESULT:{value}");
    let blocked = receipt("child-process-blocked");
    let denied = receipt("access-denied");
    let invalid = receipt("private-category");
    assert_eq!(
        parse_native_child_result(&format!("unrelated\r\n{blocked}\r\n")),
        Some("child-process-blocked")
    );
    assert_eq!(parse_native_child_result(&denied), Some("access-denied"));
    assert_eq!(parse_native_child_result(""), None);
    assert_eq!(parse_native_child_result(&invalid), None);
    for stderr in [
        format!("{blocked}\n{blocked}"),
        format!("{blocked}\n{denied}"),
        format!("{invalid}\n{blocked}"),
        format!("{blocked}\n{invalid}"),
    ] {
        assert_eq!(parse_native_child_result(&stderr), None, "{stderr}");
    }
}

#[test]
fn native_child_loader_diagnostics_keep_only_single_fixed_values() {
    let recognized = concat!(
        "OFOX_LPAC_NATIVE_CHILD_RESULT:module-load-failed\n",
        "OFOX_LPAC_NATIVE_CHILD_LOAD_CODE:ERR_DLOPEN_FAILED\n",
        "OFOX_LPAC_NATIVE_CHILD_MODULE_ARG_NAMESPACED:true\n",
        "OFOX_LPAC_NATIVE_CHILD_LEAF_STAT:file\n",
        "OFOX_LPAC_NATIVE_CHILD_REALPATH:failed\n",
        "OFOX_LPAC_NATIVE_CHILD_LOADER_WIN32:193\n",
        "OFOX_LPAC_NATIVE_CHILD_SKIA_LOAD:loaded\n",
    );
    let private = "private-addon-path-and-token";
    let mut trace = ProbeTrace::new();
    trace.engine(ProbeStage::NodeIsolation);
    let mut inspect = |stderr| {
        assert!(trace
            .success(EngineOutput {
                status: Some(1),
                timed_out: false,
                stdout: private.into(),
                stderr,
            })
            .is_err());
        trace.engine.clone().unwrap()
    };
    let evidence = inspect(format!("{recognized}{private}\n"));
    assert_eq!(evidence["nativeChildResult"], "module-load-failed");
    assert_eq!(evidence["nativeChildLoadCode"], "ERR_DLOPEN_FAILED");
    assert_eq!(evidence["nativeChildModuleArgNamespaced"], true);
    assert_eq!(evidence["nativeChildLeafStat"], "file");
    assert_eq!(evidence["nativeChildRealpath"], "failed");
    assert_eq!(evidence["nativeChildLoaderWin32"], "193");
    assert_eq!(evidence["nativeChildSkiaLoad"], "loaded");
    assert!(!evidence.to_string().contains(private));

    let duplicate = inspect(format!("{recognized}{recognized}"));
    for key in [
        "nativeChildResult",
        "nativeChildLoadCode",
        "nativeChildModuleArgNamespaced",
        "nativeChildLeafStat",
        "nativeChildRealpath",
        "nativeChildLoaderWin32",
        "nativeChildSkiaLoad",
    ] {
        assert!(duplicate[key].is_null(), "{key}");
    }
    let unknown = inspect(format!(
        "OFOX_LPAC_NATIVE_CHILD_LOAD_CODE:{private}\nOFOX_LPAC_NATIVE_CHILD_LOADER_WIN32:0193\n"
    ));
    assert!(unknown["nativeChildLoadCode"].is_null());
    assert!(unknown["nativeChildLoaderWin32"].is_null());
}

#[test]
fn document_fixed_probe_diagnostics_keep_progress_without_private_output() {
    let mut trace = ProbeTrace::new();
    trace.engine(ProbeStage::NodeIsolation);
    let private =
        r"C:\Users\private-account\credentials S-1-5-21-111111-222222-333333-1001 condition-secret";
    let output = EngineOutput {
        status: Some(7),
        stdout: private.into(),
        stderr: format!("{private}\nOFOX_LPAC_PROBE_STAGE:9\nOFOX_LPAC_PROBE_STAGE:99\nOFOX_LPAC_PROBE_STAGE:{private}\nOFOX_LPAC_CHILD_RESULT:{private}\nOFOX_LPAC_CHILD_RESULT:EPERM\nOFOX_LPAC_NATIVE_CHILD_RESULT:child-process-blocked\nOFOX_LPAC_NATIVE_CHILD_DENIED:367\n"),
        timed_out: false,
    };
    assert!(trace.success(output).is_err());
    let error = trace.failure(
        private,
        &["windowsBuild", "nativeCanvas", "condition-secret"],
    );
    let detail: serde_json::Value =
        serde_json::from_str(error.split_once(":probe ").unwrap().1).unwrap();
    assert_eq!(detail["stage"], "node_isolation");
    assert_eq!(detail["reason"], "other");
    assert_eq!(detail["engine"]["status"], 7);
    assert_eq!(detail["engine"]["timedOut"], false);
    assert_eq!(detail["engine"]["nodeCheckpointBeforeStep"], 9);
    assert_eq!(detail["engine"]["childSpawnResult"], "EPERM");
    assert_eq!(
        detail["engine"]["nativeChildResult"],
        "child-process-blocked"
    );
    assert_eq!(detail["engine"]["nativeChildDenied"], true);
    assert_eq!(
        detail["completedChecks"],
        serde_json::json!(["windowsBuild", "nativeCanvas"])
    );
    for secret in [
        "private-account",
        "credentials",
        "111111",
        "222222",
        "333333",
        "condition-secret",
        "C:\\Users",
    ] {
        assert!(!error.contains(secret));
    }
    trace.engine(ProbeStage::PythonCreate);
    assert!(trace
        .success(EngineOutput {
            status: None,
            stdout: String::new(),
            stderr: private.into(),
            timed_out: true
        })
        .is_err());
    let error = trace.failure(UNAVAILABLE, &["windowsBuild"]);
    let detail: serde_json::Value =
        serde_json::from_str(error.split_once(":probe ").unwrap().1).unwrap();
    assert_eq!(detail["stage"], "python_create");
    assert_eq!(detail["engine"]["timedOut"], true);
    assert_eq!(detail["engine"]["status"], serde_json::Value::Null);
    assert_eq!(detail["reason"], "process_timeout");
    assert!(detail["engine"]["nodeCheckpointBeforeStep"].is_null());
    assert!(detail["engine"]["nativeChildResult"].is_null());
    assert_eq!(detail["engine"]["nativeChildDenied"], false);
    assert_eq!(
        detail["completedChecks"],
        serde_json::json!(["windowsBuild"])
    );
}

#[test]
fn document_fixed_probe_errors_keep_only_numeric_native_statuses() {
    let trace = ProbeTrace::new();
    let error = trace.failure("assistant_document_sandbox_win32_80070005_at_123", &[]);
    let detail: serde_json::Value =
        serde_json::from_str(error.split_once(":probe ").unwrap().1).unwrap();
    assert_eq!(detail["native"]["code"], "80070005");
    assert_eq!(detail["native"]["sourceLine"], 123);
    let error = trace.failure(
        "assistant_document_sandbox_win32_80070005_at_123 C:\\private\\secret",
        &[],
    );
    assert!(!error.contains("secret"));
    assert!(!error.contains("80070005"));
    let raw = format!("{UNAVAILABLE}:cache_acl_mismatch {{\"actual\":{{\"control\":\"9814\",\"revision\":1,\"private\":\"S-1-5-21-private condition-secret\"}},\"expected\":{{\"control\":\"9014\",\"revision\":1}}}}");
    let error = trace.failure(&raw, &[]);
    let detail: serde_json::Value =
        serde_json::from_str(error.split_once(":probe ").unwrap().1).unwrap();
    assert_eq!(detail["native"]["actualControl"], "9814");
    assert_eq!(detail["native"]["expectedControl"], "9014");
    assert!(!error.contains("private"));
    assert!(!error.contains("condition-secret"));
}

#[test]
fn document_fixed_probe_worker_failure_keeps_numeric_evidence_after_cleanup() {
    let mut trace = ProbeTrace::new();
    trace.engine(ProbeStage::NodeIsolation);
    let observation = trace.observation.clone();
    observation.enter(Phase::TokenMitigations);
    observation.evidence(|evidence| {
        evidence.app_container = Some(1);
        evidence.less_privileged = Some(1);
        evidence.package_matches = Some(true);
        evidence.capability_groups = Some(1);
        evidence.capability_matches = Some(true);
        evidence.integrity_subauthorities = Some(1);
        evidence.integrity_rid = Some(4096);
        evidence.child_policy = Some(1);
        evidence.image_policy = Some(0);
        evidence.native_status = Some(5);
        evidence.stderr_receive = Some(Receive::Disconnected);
    });
    observation.failed();
    observation.enter(Phase::TaskCleanup);
    observation.evidence(|evidence| evidence.task_cleanup = Some(true));
    observation.enter(Phase::ProfileCleanup);
    observation.evidence(|evidence| evidence.profile_cleanup = Some(true));
    let private =
        r"C:\Users\private-account\credentials S-1-5-21-111111-222222-333333-1001 condition-secret";
    let error = trace.failure(private, &["windowsBuild", "condition-secret"]);
    let detail: serde_json::Value =
        serde_json::from_str(error.split_once(":probe ").unwrap().1).unwrap();
    assert_eq!(detail["worker"]["firstFailure"], "token_mitigations");
    assert_eq!(detail["worker"]["stage"], "profile_cleanup");
    assert_eq!(detail["worker"]["evidence"]["imagePolicy"], 0);
    assert_eq!(detail["worker"]["evidence"]["nativeStatus"], 5);
    assert_eq!(
        detail["worker"]["evidence"]["stderrReceive"],
        "disconnected"
    );
    assert_eq!(detail["worker"]["evidence"]["taskCleanup"], true);
    assert_eq!(detail["worker"]["evidence"]["profileCleanup"], true);
    assert!(detail["engine"].is_null());
    assert_eq!(
        detail["completedChecks"],
        serde_json::json!(["windowsBuild"])
    );
    for secret in [
        "private-account",
        "credentials",
        "111111",
        "condition-secret",
        "C:\\Users",
    ] {
        assert!(!error.contains(secret));
    }
}

#[test]
fn document_fixed_probe_owner_mismatch_keeps_original_failure() {
    let root = tempfile::tempdir().unwrap();
    let user = current_user().unwrap();
    let path = root.path().join("owned-cache-fixture");
    create_directory(&path, &private_sddl(&user)).unwrap();
    let observation = Observer::fixed_probe();
    let error =
        owned_directory_observed(&path, "synthetic mismatched owner", &observation).unwrap_err();
    observation.failed();
    assert_eq!(error, UNAVAILABLE);
    assert_eq!(
        owned_directory(&path, "synthetic mismatched owner").unwrap_err(),
        error
    );
    let report = observation.snapshot().unwrap();
    assert_eq!(report["firstFailure"], "cache_owner_match");
    assert_eq!(report["evidence"]["cacheOwnerMatches"], false);
    assert!(!report.to_string().contains(&user));
}

#[test]
fn document_win32_paths_are_lexical_extended_absolute_paths() {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    for (input, expected) in [
        (
            r"C:\public resources\中文\file",
            r"\\?\C:\public resources\中文\file",
        ),
        (
            r"C:/public resources/中文/file",
            r"\\?\C:\public resources\中文\file",
        ),
        (
            r"\\server\share\中文\file",
            r"\\?\UNC\server\share\中文\file",
        ),
        (
            r"//server/share/中文/file",
            r"\\?\UNC\server\share\中文\file",
        ),
        (
            r"\\?\C:\public resources\中文\file",
            r"\\?\C:\public resources\中文\file",
        ),
    ] {
        let encoded = wide_path(Path::new(input)).unwrap();
        assert_eq!(encoded.last(), Some(&0));
        assert_eq!(OsString::from_wide(&encoded[..encoded.len() - 1]), expected);
    }
    for invalid in [
        r"relative\file",
        r"C:relative\file",
        r"C:\public\..\secret",
        r"C:\public\.\file",
        r"\\?\C:\public/../secret",
        r"\\?\C:\public/normal/file",
        r"\\?\UNC\server\share\public/../secret",
        r"\\.\PhysicalDrive0",
    ] {
        assert!(wide_path(Path::new(invalid)).is_err());
    }
}

#[test]
fn document_workspace_cleanup_unlinks_junction_without_reading_target() {
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("sentinel"), b"preserved").unwrap();
    let cap = RuntimeCapability::new().unwrap();
    let user = current_user().unwrap();
    let mut profile = Profile::new(&cap).unwrap();
    profile.make_low_profile().unwrap();
    let mut workspace = task_directory(&user, profile.sid.0).unwrap();
    let status = std::process::Command::new("cmd.exe")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(workspace.0.join("outside-junction"))
        .arg(outside.path())
        .status()
        .unwrap();
    assert!(status.success());
    let task_path = workspace.0.clone();
    workspace.dispose().unwrap();
    profile.dispose().unwrap();
    assert!(!task_path.exists());
    assert_eq!(
        fs::read(outside.path().join("sentinel")).unwrap(),
        b"preserved"
    );
}

#[test]
fn document_cleanup_failure_is_reported_and_can_be_retried() {
    let capability = RuntimeCapability::new().unwrap();
    let user = current_user().unwrap();
    let mut profile = Profile::new(&capability).unwrap();
    profile.make_low_profile().unwrap();
    let mut workspace = task_directory(&user, profile.sid.0).unwrap();
    fs::write(workspace.0.join("locked"), b"owned test data").unwrap();
    let locked = open_regular(&workspace.0, &workspace.0.join("locked"), 1024).unwrap();
    assert_eq!(
        workspace.dispose().unwrap_err(),
        "assistant_document_sandbox_cleanup_failed"
    );
    drop(locked);
    workspace.dispose().unwrap();
    profile.dispose().unwrap();
    assert!(!workspace.0.exists());
}

#[tokio::test]
#[serial_test::serial]
async fn failed_profile_cleanup_revokes_admission_before_another_engine_can_start() {
    // A synthetic executable must never be launched. Its deliberately seeded
    // proof lets this exercise cleanup revocation without a paid/model run.
    let public = tempfile::tempdir().unwrap();
    fs::create_dir(public.path().join("node")).unwrap();
    let node = public.path().join("node/node.exe");
    fs::write(&node, b"synthetic executable; must never launch").unwrap();
    let capability = RuntimeCapability::new().unwrap();
    let cached = cache_runtime(public.path(), &capability, &current_user().unwrap()).unwrap();
    ADMITTED
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .insert(cached.source, cached.digest);
    assert!(windows_document_engine_proven(public.path()));
    let mut profile = Profile::new(&capability).unwrap();
    profile.make_low_profile().unwrap();
    let folder = profile.directory.as_ref().unwrap().clone();
    let marker = folder.join("held-open-test-file");
    fs::write(&marker, b"synthetic lock").unwrap();
    let locked = open_regular(&folder, &marker, 1024).unwrap();
    assert_eq!(
        dispose_profile(&mut profile).unwrap_err(),
        "assistant_document_sandbox_cleanup_failed"
    );
    assert!(!windows_document_engine_proven(public.path()));
    let task = tempfile::tempdir().unwrap();
    let home = task.path().join("home");
    fs::create_dir(&home).unwrap();
    assert_eq!(
        run_windows_engine_limited(
            &node,
            &[],
            task.path(),
            &home,
            public.path(),
            Duration::from_secs(1),
            1024
        )
        .await
        .unwrap_err(),
        "assistant_document_sandbox_unproven_runtime"
    );
    drop(locked);
    dispose_profile(&mut profile).unwrap();
}

#[tokio::test]
#[serial_test::serial]
async fn document_child_crash_cleans_task_and_profile_before_receipt() {
    let root = runtime();
    ensure_windows_document_engine_ready(&root).await.unwrap();
    let task = tempfile::tempdir().unwrap();
    let home = task.path().join("home");
    fs::create_dir(&home).unwrap();
    let sequence = RUN_SEQUENCE.load(Ordering::Acquire);
    let out = run_windows_engine_limited(&root.join("node/node.exe"),
        &["-e", "setTimeout(() => require('node:fs').writeFileSync('late', 'bad'), 2000); process.abort();"],
        task.path(), &home, &root, Duration::from_secs(15), 4096).await.unwrap();
    assert!(out.status.is_some_and(|status| status != 0));
    let receipts = windows_document_sandbox_receipts(sequence);
    let receipt = receipts
        .iter()
        .find(|row| row["trustedProbe"] == false)
        .unwrap();
    assert_eq!(receipt["cleanupComplete"], true);
    assert!(!std::env::temp_dir()
        .join(receipt["taskId"].as_str().unwrap())
        .exists());
    assert!(!task.path().join("late").exists());
}

#[tokio::test]
#[serial_test::serial]
async fn cancelling_an_active_document_job_cleans_before_receipt_and_no_late_write() {
    let root = runtime();
    ensure_windows_document_engine_ready(&root).await.unwrap();
    let task = tempfile::tempdir().unwrap();
    let home = task.path().join("home");
    fs::create_dir(&home).unwrap();
    let canonical = task.path().canonicalize().unwrap();
    let original = task.path().to_path_buf();
    let sequence = RUN_SEQUENCE.load(Ordering::Acquire);
    let running = tokio::spawn(async move {
        run_windows_engine_limited(&root.join("node/node.exe"),
            &["-e", "setTimeout(() => require('node:fs').writeFileSync('late', 'bad'), 4000); setInterval(() => {}, 1000);"],
            &original, &home, &root, Duration::from_secs(30), 4096).await
    });
    let sandbox = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let active = ACTIVE_TASKS
                .get_or_init(Default::default)
                .lock()
                .unwrap()
                .get(&canonical)
                .cloned();
            if let Some(path) = active {
                break path;
            }
            assert!(
                !running.is_finished(),
                "the controlled job failed before starting"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    running.abort();
    let _ = running.await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while ACTIVE_TASKS
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .contains_key(&canonical)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(!sandbox.exists());
    assert!(!task.path().join("late").exists());
    let receipts = windows_document_sandbox_receipts(sequence);
    let row = receipts
        .iter()
        .find(|row| row["taskId"].as_str() == sandbox.file_name().and_then(OsStr::to_str))
        .unwrap();
    assert_eq!(row["cancelled"], true);
    assert_eq!(row["cleanupComplete"], true);
}

#[tokio::test]
#[serial_test::serial]
async fn cancelling_after_exit_stops_all_copyback_publication() {
    cancel_at_copyback(CopybackPoint::Drained).await;
}

#[tokio::test]
#[serial_test::serial]
async fn cancelling_between_copyback_files_stops_remaining_publication() {
    cancel_at_copyback(CopybackPoint::Published(1)).await;
}

#[tokio::test]
#[serial_test::serial]
async fn cancelling_after_staging_fsync_does_not_publish_the_staged_file() {
    cancel_at_copyback(CopybackPoint::BeforeRename).await;
}

async fn cancel_at_copyback(point: CopybackPoint) {
    let regression = match point {
        CopybackPoint::Drained => "COPYBACK_CANCEL_REGRESSION_AFTER_EXIT",
        CopybackPoint::Published(_) => "COPYBACK_CANCEL_REGRESSION_BETWEEN_FILES",
        CopybackPoint::BeforeRename => "COPYBACK_CANCEL_REGRESSION_BEFORE_RENAME",
    };
    let root = runtime();
    ensure_windows_document_engine_ready(&root).await.unwrap();
    let task = tempfile::tempdir().unwrap();
    let home = task.path().join("home");
    fs::create_dir(&home).unwrap();
    let canonical = task.path().canonicalize().unwrap();
    let (reached, started) = std::sync::mpsc::sync_channel(1);
    let (resume, resumed) = std::sync::mpsc::sync_channel(1);
    COPYBACK_GATES
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .insert(
            canonical.clone(),
            Arc::new(CopybackGate {
                point,
                reached,
                resume: Mutex::new(resumed),
            }),
        );
    let original = task.path().to_path_buf();
    let runtime = root.clone();
    let sequence = RUN_SEQUENCE.load(Ordering::Acquire);
    let running = tokio::spawn(async move {
        run_windows_engine_limited(&runtime.join("node/node.exe"),
                &["-e", "const f=require('node:fs'); f.writeFileSync('a.txt','first'); f.writeFileSync('b.txt','second');"],
                &original, &home, &runtime, Duration::from_secs(30), 4096).await
    });
    tokio::task::spawn_blocking(move || started.recv_timeout(Duration::from_secs(60)))
        .await
        .unwrap()
        .expect("controlled successful child must reach the copyback handshake");
    let sandbox = ACTIVE_TASKS
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .get(&canonical)
        .cloned()
        .unwrap();
    running.abort();
    let _ = running.await;
    resume.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while ACTIVE_TASKS
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .contains_key(&canonical)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    COPYBACK_GATES
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .remove(&canonical);
    assert_eq!(
        task.path().join("a.txt").exists(),
        point == CopybackPoint::Published(1),
        "{regression}: first output was published after cancellation"
    );
    assert!(
        !task.path().join("b.txt").exists(),
        "{regression}: remaining output was published after cancellation"
    );
    assert!(fs::read_dir(task.path()).unwrap().all(|entry| !entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".ofox-publish-")));
    assert!(!sandbox.exists());
    let receipts = windows_document_sandbox_receipts(sequence);
    let row = receipts
        .iter()
        .find(|row| row["taskId"].as_str() == sandbox.file_name().and_then(OsStr::to_str))
        .unwrap();
    assert_eq!(
        row["cancelled"], true,
        "{regression}: cancellation was lost"
    );
    assert_eq!(
        row["status"],
        serde_json::Value::Null,
        "{regression}: cancelled copyback reported successful completion"
    );
    assert_eq!(row["cleanupComplete"], true);
}

#[tokio::test]
#[serial_test::serial]
async fn public_runner_refuses_unproven_or_changed_runtime_before_launch() {
    let public = tempfile::tempdir().unwrap();
    fs::create_dir(public.path().join("node")).unwrap();
    let node = public.path().join("node/node.exe");
    fs::write(&node, b"synthetic executable; must never launch").unwrap();
    let task = tempfile::tempdir().unwrap();
    let home = task.path().join("home");
    fs::create_dir(&home).unwrap();
    let run = || {
        run_windows_engine_limited(
            &node,
            &[],
            task.path(),
            &home,
            public.path(),
            Duration::from_secs(1),
            1024,
        )
    };
    assert_eq!(
        run().await.unwrap_err(),
        "assistant_document_sandbox_unproven_runtime"
    );
    let cap = RuntimeCapability::new().unwrap();
    let cached = cache_runtime(public.path(), &cap, &current_user().unwrap()).unwrap();
    ADMITTED
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .insert(cached.source.clone(), cached.digest.clone());
    let other = tempfile::tempdir().unwrap();
    fs::create_dir(other.path().join("node")).unwrap();
    let other_node = other.path().join("node/node.exe");
    fs::copy(&node, &other_node).unwrap();
    let other_cache = cache_runtime(other.path(), &cap, &current_user().unwrap()).unwrap();
    assert_eq!(other_cache.digest, cached.digest);
    assert_ne!(other_cache.source, cached.source);
    assert_eq!(
        run_windows_engine_limited(
            &other_node,
            &[],
            task.path(),
            &home,
            other.path(),
            Duration::from_secs(1),
            1024,
        )
        .await
        .unwrap_err(),
        "assistant_document_sandbox_unproven_runtime",
        "identical bytes cannot borrow another runtime path's proof"
    );
    fs::write(
        &node,
        b"changed synthetic executable; must still never launch",
    )
    .unwrap();
    assert_eq!(
        run().await.unwrap_err(),
        "assistant_document_sandbox_unproven_runtime"
    );
    ADMITTED
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .remove(&cached.source);
}

#[test]
fn warm_public_cache_rejects_changed_cached_bytes() {
    let public = tempfile::tempdir().unwrap();
    fs::write(
        public.path().join("resource"),
        format!("original public asset {}", uuid::Uuid::new_v4()),
    )
    .unwrap();
    let capability = RuntimeCapability::new().unwrap();
    let user = current_user().unwrap();
    let cached = cache_runtime(public.path(), &capability, &user).unwrap();
    fs::write(cached.root.join("resource"), b"corrupt cached public asset").unwrap();
    assert!(cache_runtime(public.path(), &capability, &user).is_err());
    // Clean only this test's known complete public cache, not another task.
    fs::remove_dir_all(&cached.root).unwrap();
}

#[test]
fn fixed_probe_reuses_source_proof_but_rechecks_private_cache() {
    let public = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let resource = format!("fixed probe asset {}", uuid::Uuid::new_v4());
    fs::write(public.path().join("resource"), &resource).unwrap();
    fs::write(other.path().join("resource"), &resource).unwrap();
    let capability = RuntimeCapability::new().unwrap();
    let user = current_user().unwrap();
    let cached = cache_runtime(public.path(), &capability, &user).unwrap();
    let observation = Observer::timings_only();

    recheck_probe_cache(public.path(), &cached, &capability, &user, &observation).unwrap();
    let timings = observation.timings().unwrap();
    let timings = timings.as_array().unwrap();
    for required in ["cache_acl", "cache_digest"] {
        assert!(timings.iter().any(|entry| entry["stage"] == required));
    }
    assert!(!timings
        .iter()
        .any(|entry| entry["stage"] == "cache_source_digest"));
    assert_eq!(
        recheck_probe_cache(other.path(), &cached, &capability, &user, &observation).unwrap_err(),
        RUNTIME_CHANGED
    );
    fs::write(cached.root.join("resource"), b"corrupt fixed probe asset").unwrap();
    assert_eq!(
        recheck_probe_cache(public.path(), &cached, &capability, &user, &observation).unwrap_err(),
        UNSAFE_FILE
    );
    fs::remove_dir_all(&cached.root).unwrap();
}
