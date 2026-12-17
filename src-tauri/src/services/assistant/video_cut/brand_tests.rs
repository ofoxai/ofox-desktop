use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};

async fn setup_timeline(f: &Fixture) -> Timeline {
    let source = f.import().await;
    let clips = f
        .project
        .prepare(&Action::Render {
            source_ids: vec![source.clone(), source],
            job_id: id(),
        })
        .unwrap()
        .cut
        .sequence;
    f.host
        .video_cut(
            f.request(Action::Edit {
                version: None,
                clips,
                mix: None,
            }),
            no_picker,
        )
        .await
        .unwrap()
        .unwrap()
        .timeline
        .unwrap()
}
fn package(version: &str, logo: &str, atlas: &str) -> Action {
    serde_json::from_value(
        json!({"action":"package","version":version,"jobId":id(),"atlas":atlas,"brand":{
           "logo":{"sourceId":logo,"corner":"topLeft","startFrame":12,"endFrame":48},
           "title":{"text":"Fresh","startFrame":0,"endFrame":24},
           "captions":[{"text":"青柠","startFrame":24,"endFrame":60}]
        }}),
    )
    .unwrap()
}

fn change_script(p: &Project, withdrawn: Option<&str>) {
    p.store
        .mutate(&p.scope.session_id, |r| {
            let plan = r.messages[0].video_project.as_mut().unwrap();
            plan.shots[0].composition = "new view".into();
            if let Some(term) = withdrawn {
                plan.withdrawn.push(term.to_owned());
            }
            plan.edit_history.push(
                serde_json::from_value(json!({
                    "id": id(), "at": 2, "diffs": [], "withdrawal": withdrawn.is_some()
                }))
                .unwrap(),
            );
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn video_cut_withdrawal_rejects_late_renders_even_without_a_timeline() {
    for apex in ["ofox.ai", "ofox.io"] {
        let f = setup(apex);
        let source = f.import().await;
        let action = Action::Render {
            source_ids: vec![source.clone(), source],
            job_id: id(),
        };
        let old = f.project.prepare(&action).unwrap();
        let output = old.stage.path().join("cut.mp4");
        fs::write(&output, CLIP).unwrap();
        change_script(&f.project, None);
        let result = f.project.publish(&output, Some(old.cut), || Ok(()));
        assert_eq!(result.unwrap_err(), timeline::STALE);
        let lib = f.project.inspect().unwrap();
        assert!(lib.outputs.is_empty() && lib.timeline.is_none());
        assert_eq!(lib.sources.len(), 1);
        assert!(f.project.prepare(&action).is_ok());
    }
}

#[test]
fn video_cut_withdrawal_rejects_previews_for_old_scripts() {
    let f = setup("ofox.ai");
    let project = &f.project;
    let record = project
        .store
        .load_record(&project.scope.session_id)
        .unwrap();
    let shot = project.plan(&record).unwrap().shots[0].id.clone();
    let scene = serde_json::from_value(json!({"camera":"orbit","shape":"bottle"})).unwrap();
    let (dir, preview) = project.preview(shot, scene).unwrap();
    let path = dir.path().join("previs.mp4");
    fs::write(&path, CLIP).unwrap();
    change_script(project, None);
    assert_eq!(
        project
            .publish_file(&path, None, Some(preview), || Ok(()))
            .unwrap_err(),
        timeline::STALE
    );
    assert!(project.inspect().unwrap().previews.is_empty());
}

#[tokio::test]
async fn video_cut_withdrawal_rechecks_the_draft_after_choosing_a_destination() {
    let f = setup("ofox.io");
    let source = f.import().await;
    let prepared = f
        .project
        .prepare(&Action::Render {
            source_ids: vec![source.clone(), source],
            job_id: id(),
        })
        .unwrap();
    let output = prepared.stage.path().join("cut.mp4");
    fs::write(&output, CLIP).unwrap();
    let lib = f
        .project
        .publish(&output, Some(prepared.cut), || Ok(()))
        .unwrap();
    let request = f.request(Action::Deliver {
        version: lib.timeline.unwrap().version,
        job_id: id(),
    });
    let project = f.project;
    let destination = f.env.root.join("never-open-this-folder");
    let result = f
        .host
        .video_cut(request, move || {
            change_script(&project, None);
            Ok(Some(destination))
        })
        .await;
    assert_eq!(result.unwrap_err(), timeline::STALE);
}

#[tokio::test]
async fn video_cut_withdrawal_rejects_republished_layers_but_keeps_originals() {
    for (apex, term) in [("ofox.ai", "青柠"), ("ofox.io", "fresh")] {
        let f = setup(apex);
        let initial = setup_timeline(&f).await;
        let labels = |version: &str| {
            // The local render stub only consumes the 576 x 160 RGBA atlas header.
            let mut header = [0u8; 33];
            header[..16].copy_from_slice(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
            header[16..20].copy_from_slice(&576u32.to_be_bytes());
            header[20..24].copy_from_slice(&160u32.to_be_bytes());
            header[24..26].copy_from_slice(&[8, 6]);
            serde_json::from_value(json!({
                "action":"package","version":version,"jobId":id(),"atlas":STANDARD.encode(header),
                "brand":{"title":{"text":"Fresh","startFrame":0,"endFrame":24},
                "captions":[{"text":"青柠","startFrame":24,"endFrame":60}]}
            }))
            .unwrap()
        };
        let old = f.project.prepare(&labels(&initial.version)).unwrap();
        let output = old.stage.path().join("cut.mp4");
        fs::write(&output, CLIP).unwrap();
        fs::write(old.stage.path().join("clean.mp4"), CLIP).unwrap();
        let lib = f
            .project
            .publish(&output, Some(old.cut), || Ok(()))
            .unwrap();
        let t = lib.timeline.unwrap();
        let version = t.version.clone();
        let assemble = Action::Assemble {
            version: version.clone(),
            job_id: id(),
        };
        let deliver = || {
            f.request(Action::Deliver {
                version: version.clone(),
                job_id: id(),
            })
        };
        assert!(f.host.video_cut(deliver(), || Ok(None)).await.is_ok());
        assert!(f.project.prepare(&assemble).is_ok());
        change_script(&f.project, Some(term));
        assert!(f.project.prepare(&assemble).is_err());
        assert!(f.project.prepare(&labels(&version)).is_err());
        assert!(f.host.video_cut(deliver(), || Ok(None)).await.is_err());
        assert!(f
            .project
            .edit(
                Action::Restore {
                    version: Some(version.clone()),
                    attachment_id: t.output_id.clone().unwrap(),
                },
                || Ok(())
            )
            .is_err());
        let kept = f.project.inspect().unwrap();
        assert_eq!(kept.timeline, Some(t));
        assert_eq!(kept.outputs.len(), 1);
        // Explicitly clearing the retired layer must still be possible.
        let clean = Action::Package {
            version,
            job_id: id(),
            brand: Default::default(),
            atlas: None,
        };
        assert!(f.project.prepare(&clean).is_ok());

        // Withdrawing both the recorded voice and its caption must not
        // deadlock the mixer and the title editor. Neither step may publish.
        let p = &f.project;
        p.store
            .mutate(&p.scope.session_id, |r| {
                let plan = r.messages[0].video_project.as_mut().unwrap();
                let cut = plan.timeline.as_mut().unwrap();
                cut.mix.include_narration(&id(), 0);
                Ok(())
            })
            .unwrap();
        assert!(p.prepare(&clean).is_err());
        let current = p.inspect().unwrap().timeline.unwrap();
        let repaired = p
            .edit(
                Action::Edit {
                    version: Some(current.version),
                    clips: current.clips,
                    mix: Some(Default::default()),
                },
                || Ok(()),
            )
            .unwrap();
        let draft = repaired.timeline.unwrap();
        assert!(draft.output_id.is_none());
        assert_eq!(repaired.outputs.len(), 1);
        assert!(p
            .prepare(&Action::Assemble {
                version: draft.version.clone(),
                job_id: id(),
            })
            .is_err());
        assert!(p
            .prepare(&Action::Package {
                version: draft.version,
                job_id: id(),
                brand: Default::default(),
                atlas: None,
            })
            .is_ok());
    }
}

#[tokio::test]
async fn video_cut_brand_rejects_non_original_logo_and_invalid_cues() {
    let f = setup("ofox.ai");
    let draft = setup_timeline(&f).await;
    let clip = draft.clips[0].source_id.as_ref().unwrap();
    assert!(f
        .project
        .prepare(&package(&draft.version, clip, "bad"))
        .is_err());
    let lib = f.project.inspect().unwrap();
    for captions in [
        json!([{"startFrame":1,"endFrame":73,"text":"test"}]),
        json!([{"startFrame":15,"endFrame":0,"text":"test"}]),
        json!([{"startFrame":1,"endFrame":12,"text":"test\n2"}]),
        json!([{"startFrame":1,"endFrame":14,"text":"test"},{"startFrame":12,"endFrame":16,"text":"next"}]),
    ] {
        let data: brand::Brand = serde_json::from_value(json!({"captions":captions})).unwrap();
        assert!(data.validate(&lib, 72).is_err());
    }
    let valid = json!({"captions":[{"startFrame":1,"endFrame":12,"text":"test"}]});
    let action = serde_json::from_value(json!({"action":"package","version":draft.version,"jobId":id(),"atlas":"AAAA","brand":valid})).unwrap();
    assert!(f.project.prepare(&action).is_err());
    assert!(f.project.inspect().unwrap().outputs.is_empty());
}

async fn marker(root: &Path, path: &str, color: &str) {
    let (ffmpeg, _) = render::binaries().unwrap();
    let filter = format!("color={color}:size=576x160:d=0.1,format=rgba");
    render::run(
        &ffmpeg,
        root,
        &[
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            &filter,
            "-frames:v",
            "1",
            "-update",
            "1",
            path,
        ]
        .map(String::from),
    )
    .await
    .unwrap();
}

async fn local_master(f: &Fixture) -> (Timeline, String) {
    let draft = setup_timeline(f).await;
    let path = f.env.root.join("mark.png");
    marker(&f.env.root, "mark.png", "red").await;
    let image = fs::read(&path).unwrap();
    let logo = f
        .host
        .video_cut(f.request(Action::ImportImage), move || Ok(Some(path)))
        .await
        .unwrap()
        .unwrap()
        .logos
        .remove(0);
    let output = f
        .host
        .video_cut(
            f.request(package(&draft.version, &logo.id, &STANDARD.encode(&image))),
            no_picker,
        )
        .await
        .unwrap()
        .unwrap();
    let srt = output.variants[&output.outputs[0].id].srt_id.clone();
    (output.timeline.unwrap(), srt)
}

#[tokio::test]
#[ignore = "requires local ffmpeg and ffprobe"]
async fn video_delivery_exports_only_current_originals_and_resumes_without_overwriting() {
    for apex in ["ofox.ai", "ofox.io"] {
        let f = setup(apex);
        let (t, _) = local_master(&f).await;
        let request = |version: &str| {
            f.request(
                serde_json::from_value(json!({"action":"deliver","version":version,"jobId":id()}))
                    .expect("delivery action"),
            )
        };
        let folder = f.env.root.join("exports");
        fs::create_dir(&folder).unwrap();
        let export = || {
            let dest = folder.clone();
            f.host
                .video_cut(request(&t.version), move || Ok(Some(dest)))
        };
        assert!(f.host.video_cut(request("stale"), no_picker).await.is_err());
        assert!(f
            .host
            .video_cut(request(&t.version), || Ok(None))
            .await
            .unwrap()
            .is_none());
        let first = serde_json::to_value(export().await.unwrap().unwrap()).unwrap();
        let dir = folder.join(first["delivery"]["folder"].as_str().unwrap());
        assert_eq!(fs::read(dir.join("clip-01.mp4")).unwrap(), CLIP);
        assert_eq!(
            fs::read(dir.join("logo.png")).unwrap(),
            fs::read(f.env.root.join("mark.png")).unwrap()
        );
        let subs = fs::read_to_string(dir.join("captions.srt")).unwrap();
        assert!(subs.contains("青柠"));
        let metadata = fs::read_to_string(dir.join("manifest.json")).unwrap();
        assert!(!metadata.contains("mark.png") && !metadata.contains(&f.project.scope.session_id));
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            4,
            "no label atlas or unrelated files"
        );
        fs::remove_file(dir.join("captions.srt")).unwrap();
        fs::write(dir.join("logo.png"), b"modified outside").unwrap();
        let again = serde_json::to_value(export().await.unwrap().unwrap()).unwrap();
        assert_eq!(again["delivery"]["written"], 1);
        assert_eq!(again["delivery"]["failed"], json!(["logo.png"]));
        assert_eq!(fs::read(dir.join("logo.png")).unwrap(), b"modified outside");
        assert_eq!(fs::read_to_string(dir.join("captions.srt")).unwrap(), subs);
        assert_eq!(fs::read(dir.join("clip-01.mp4")).unwrap(), CLIP);
        assert_eq!(
            fs::read_to_string(dir.join("manifest.json")).unwrap(),
            metadata
        );
    }
}

#[tokio::test]
#[ignore = "requires local ffmpeg and ffprobe"]
async fn video_review_checks_actual_captions_and_audio_on_local_versions() {
    let f = setup("ofox.ai");
    let (t, srt) = local_master(&f).await;
    let check = || {
        f.host.video_quality(quality::Request {
            scope: f.project.scope.clone(),
            version: t.version.clone(),
        })
    };
    let before = serde_json::to_value(check().await.expect("allow offline local review")).unwrap();
    assert_eq!(before["review"]["audio"], "aligned");
    assert_eq!(before["review"]["captions"], "aligned");
    let path = f
        .project
        .store
        .attachment_root(&f.project.scope.session_id)
        .unwrap()
        .join(srt);
    let shifted = fs::read_to_string(&path)
        .unwrap()
        .replace("00:00:01,000", "00:00:01,100");
    fs::write(&path, &shifted).unwrap();
    let after = serde_json::to_value(check().await.unwrap()).unwrap();
    assert_eq!(after["review"]["captions"], "mismatch");
    assert_eq!(
        after["review"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["kind"] == "subtitle")
            .unwrap()["frame"],
        24
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), shifted);
}
async fn active(folder: &Path, source: &str, y: u32) -> Vec<usize> {
    active_at(folder, source, 96, y).await
}
async fn active_at(folder: &Path, source: &str, x: u32, y: u32) -> Vec<usize> {
    let dir = tempfile::tempdir().unwrap();
    fs::copy(folder.join(source), dir.path().join("clip.mp4")).unwrap();
    let (ffmpeg, _) = render::binaries().unwrap();
    let crop = format!("crop=8:8:{x}:{y},format=rgb24");
    render::run(
        &ffmpeg,
        dir.path(),
        &[
            "-nostdin", "-i", "clip.mp4", "-vf", &crop, "-f", "rawvideo", "rgb",
        ]
        .map(String::from),
    )
    .await
    .unwrap();
    let pixels = fs::read(dir.path().join("rgb")).unwrap();
    assert_eq!(pixels.len(), 72 * 192);
    pixels
        .chunks_exact(192)
        .enumerate()
        .filter_map(|(n, px)| (px[0] > 190 && px[1] < 32 && px[2] < 32).then_some(n))
        .collect()
}

#[tokio::test]
#[ignore = "requires locally installed ffmpeg with libx264 and ffprobe"]
async fn video_cut_brand_exports_matching_clean_captioned_and_srt_files() {
    for apex in ["ofox.ai", "ofox.io"] {
        let f = setup(apex);
        let draft = setup_timeline(&f).await;
        let path = f.env.root.join("mark.png");
        marker(&f.env.root, "mark.png", "red").await;
        let image = fs::read(&path).unwrap();
        let logo = f
            .host
            .video_cut(f.request(Action::ImportImage), move || Ok(Some(path)))
            .await
            .unwrap()
            .unwrap()
            .logos
            .remove(0);
        let first = f
            .host
            .video_cut(
                f.request(package(&draft.version, &logo.id, &STANDARD.encode(&image))),
                no_picker,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.outputs.len(), 1);
        assert_eq!(first.sources.len(), 1);
        assert_eq!(first.logos.len(), 1);
        let output = &first.outputs[0].id;
        let extras = &first.variants[output];
        let sid = &f.project.scope.session_id;
        let folder = f.project.store.attachment_root(sid).unwrap();
        assert_eq!(
            active(&folder, output, 1056).await,
            (24..60).collect::<Vec<_>>()
        );
        assert!(active(&folder, &extras.clean_id, 1056).await.is_empty());
        assert_eq!(
            active(&folder, &extras.clean_id, 136).await,
            (12..48).collect::<Vec<_>>()
        );
        assert_eq!(
            active(&folder, &extras.clean_id, 280).await,
            (0..24).collect::<Vec<_>>()
        );
        assert_eq!(fs::read(folder.join(&logo.id)).unwrap(), image);
        let saved = tempfile::tempdir().unwrap();
        let target = saved.path().join("save.srt");
        let save = target.clone();
        let other_region = AssistantHost::new(Arc::new(Offline {
            root: f.env.root.clone(),
            identity: Identity {
                owner: f.project.scope.expected_owner.clone(),
                apex: if apex == "ofox.ai" {
                    "ofox.io"
                } else {
                    "ofox.ai"
                }
                .into(),
            },
        }));
        for attachment_id in [output, &extras.clean_id, &extras.srt_id] {
            let request = SaveMediaRequest {
                authority: DeleteRequest {
                    session_id: sid.clone(),
                    expected_owner: f.project.scope.expected_owner.clone(),
                    expected_generation: other_region.generation(),
                },
                attachment_id: attachment_id.clone(),
                open: false,
            };
            assert!(other_region
                .save_media(request, |_| panic!("cross-region file offered for export"))
                .await
                .is_err());
        }
        f.host
            .save_media(
                SaveMediaRequest {
                    authority: DeleteRequest {
                        session_id: sid.clone(),
                        expected_owner: f.project.scope.expected_owner.clone(),
                        expected_generation: f.host.generation(),
                    },
                    attachment_id: extras.srt_id.clone(),
                    open: false,
                },
                move |name| {
                    assert!(name.ends_with(".srt"));
                    Ok(Some(save))
                },
            )
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(target).unwrap(),
            "1\r\n00:00:01,000 --> 00:00:02,500\r\n青柠\r\n\r\n"
        );
        let latest = first.timeline.unwrap();
        let replay = AssistantHost::new(f.env.clone())
            .video_cut(
                f.request(Action::Assemble {
                    version: latest.version,
                    job_id: id(),
                }),
                no_picker,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(replay.timeline.unwrap().layer, latest.layer);
        assert_eq!(replay.variants.len(), 2);
        assert!(f
            .project
            .store
            .load_record(sid)
            .unwrap()
            .operations
            .is_empty());
    }
}

#[tokio::test]
#[ignore = "requires locally installed ffmpeg with libx264 and ffprobe"]
async fn video_cut_framing_reuses_generated_mp4_for_three_sizes_without_repurchase() {
    let f = setup("ofox.io");
    let source = f.import().await;
    let scope = &f.project.scope;
    let sid = &scope.session_id;
    let folder = f.project.store.attachment_root(sid).unwrap();
    // Produced clips have a source message and are not local imports.
    f.project
        .store
        .mutate(sid, |record| {
            for file in record
                .attachments
                .iter_mut()
                .chain(record.messages[0].attachments.iter_mut())
            {
                assert_eq!(file.source_message_id.as_ref(), Some(&scope.message_id));
                file.origin = Some("generated".into());
            }
            Ok(())
        })
        .unwrap();
    let initial = f
        .host
        .video_cut(
            f.request(Action::Render {
                job_id: id(),
                source_ids: vec![source.clone(), source.clone()],
            }),
            no_picker,
        )
        .await
        .unwrap()
        .unwrap()
        .timeline
        .unwrap();
    let saved = fs::read(folder.join(initial.output_id.as_ref().unwrap())).unwrap();
    let path = f.env.root.join("logo.png");
    marker(&f.env.root, "logo.png", "red").await;
    let atlas = STANDARD.encode(fs::read(&path).unwrap());
    let logo = f
        .host
        .video_cut(f.request(Action::ImportImage), move || Ok(Some(path)))
        .await
        .unwrap()
        .unwrap()
        .logos
        .remove(0);
    let mut latest = f
        .host
        .video_cut(
            f.request(package(&initial.version, &logo.id, &atlas)),
            no_picker,
        )
        .await
        .unwrap()
        .unwrap()
        .timeline
        .unwrap();
    let (_, probe) = render::binaries().unwrap();
    for (shape, fit, expected, x, y) in [
        ("landscape", "safe", "1280x720", 640, 568),
        ("square", "safe", "960x960", 480, 784),
        ("portrait", "safe", "720x1280", 360, 1056),
        ("landscape", "cover", "1280x720", 640, 568),
    ] {
        let action=serde_json::from_value(json!({"action":"reframe","version":latest.version,"jobId":id(),"framing":{"shape":shape,"fit":fit,"anchor":"center"}})).unwrap();
        let result = f
            .host
            .video_cut(f.request(action), no_picker)
            .await
            .unwrap()
            .unwrap();
        latest = result.timeline.unwrap();
        let output = latest.output_id.as_ref().unwrap();
        assert_eq!(latest.clips, initial.clips);
        assert_eq!(latest.framing, result.layouts[output]);
        let extra = &result.variants[output];
        for file in [output, &extra.clean_id] {
            let args = [
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height",
                "-of",
                "csv=p=0:s=x",
                file,
            ]
            .map(String::from);
            assert_eq!(
                render::run(&probe, &folder, &args).await.unwrap().trim(),
                expected
            );
        }
        assert_eq!(
            active_at(&folder, output, x, y).await,
            (24..60).collect::<Vec<_>>()
        );
        assert!(active_at(&folder, &extra.clean_id, x, y).await.is_empty());
    }
    let restored = f
        .host
        .video_cut(
            f.request(Action::Restore {
                version: Some(latest.version),
                attachment_id: initial.output_id.clone().unwrap(),
            }),
            no_picker,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(restored.timeline.unwrap().framing, initial.framing);
    assert_eq!(restored.outputs.len(), 6);
    assert_eq!(fs::read(folder.join(source)).unwrap(), CLIP);
    assert_eq!(
        fs::read(folder.join(initial.output_id.unwrap())).unwrap(),
        saved
    );
    assert!(f
        .project
        .store
        .load_record(sid)
        .unwrap()
        .operations
        .is_empty());
}
