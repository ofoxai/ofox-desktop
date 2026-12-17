//! One gateway image attempt. Authentication retry belongs to the host.
use super::media::{ImageRequest, CREDITS, INVALID, SAFETY, UNKNOWN};
use super::provenance::{Receipt, Response};
use base64::Engine;
use serde_json::{json, Value};

pub(super) struct InputImage {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub(super) struct Failure {
    pub receipt: Option<Receipt>,
    pub code: String,
    pub unbilled: bool,
    pub detail: Option<String>,
}

pub(super) async fn request(
    client: &reqwest::Client,
    gateway: &str,
    key: &str,
    model: &str,
    prompt: &str,
    params: &ImageRequest,
    input: Option<&InputImage>,
) -> Result<Response, Failure> {
    let unknown = || Failure {
        receipt: None,
        detail: None,
        code: UNKNOWN.into(),
        unbilled: false,
    };
    let mut fields = json!({"model":model,"prompt":prompt});
    if let Some(n) = params.n {
        fields["n"] = json!(n);
    }
    if let Some(size) = &params.size {
        fields["size"] = json!(size);
    }
    if let Some(quality) = &params.quality {
        fields["quality"] = json!(quality);
    }
    if let Some(format) = &params.output_format {
        fields["output_format"] = json!(format);
    }
    if let Some(level) = &params.complexity {
        fields["complexity"] = json!(level);
    }
    if let Some(frames) = params.frame_count {
        fields["frame_count"] = json!(frames);
    }
    if let Some(ms) = params.frame_duration_ms {
        fields["frame_duration_ms"] = json!(ms);
    }
    if let Some(writer) = &params.svg_model {
        fields["svg"] = json!({"model":writer});
    }
    let native = matches!(
        model,
        "google/gemini-2.5-flash-image"
            | "google/gemini-3-pro-image"
            | "google/gemini-3.1-flash-image"
            | "google/gemini-3.1-flash-lite-image"
            | "google/gemini-nano-banana-2.1"
            | "google/gemini-nano-banana-3"
    ) && (params.resolution.is_some() || params.aspect_ratio.is_some());
    let endpoint = if native {
        format!("gemini/v1beta/models/{model}:generateContent")
    } else if input.is_some() {
        "v1/images/edits".into()
    } else {
        "v1/images/generations".into()
    };
    // Only a host-resolved base is accepted by this private function. Never
    // use a provider-supplied URL for an authenticated image request.
    let mut request = client
        .post(format!("{}/{endpoint}", gateway.trim_end_matches('/')))
        .timeout(std::time::Duration::from_secs(600));
    if native {
        request = request.header("x-goog-api-key", key);
        let mut config = json!({});
        if let Some(ratio) = &params.aspect_ratio {
            config["aspectRatio"] = json!(ratio);
        }
        if let Some(size) = &params.resolution {
            config["imageSize"] = json!(size);
        }
        let mut parts = vec![json!({"text":prompt})];
        if let Some(file) = input {
            parts.push(json!({"inlineData":{"mimeType":file.mime, "data":base64::engine::general_purpose::STANDARD.encode(&file.bytes)}}));
        }
        request = request.json(&json!({"contents":[{"role":"user","parts":parts}],
            "generationConfig":{"responseModalities":["IMAGE"],"imageConfig":config}}));
    } else {
        request = request.bearer_auth(key);
        if let Some(ratio) = &params.aspect_ratio {
            fields["aspect_ratio"] = json!(ratio);
        }
        if let Some(resolution) = &params.resolution {
            fields["resolution"] = json!(resolution);
        }
        if let Some(input) = input {
            let mut form = reqwest::multipart::Form::new();
            for (key, value) in fields.as_object().expect("object") {
                form = form.text(
                    key.clone(),
                    value
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| value.to_string()),
                );
            }
            let part = reqwest::multipart::Part::bytes(input.bytes.clone())
                .file_name(input.name.clone())
                .mime_str(&input.mime)
                .map_err(|_| Failure {
                    receipt: None,
                    detail: None,
                    code: INVALID.into(),
                    unbilled: true,
                })?;
            request = request.multipart(form.part("image", part));
        } else {
            request = request.json(&fields);
        }
    }
    let mut response = request.send().await.map_err(|_| unknown())?;
    let status = response.status();
    let receipt = Receipt::from_response(&response, key);
    let unknown = || Failure {
        receipt: Some(receipt.clone()),
        ..unknown()
    };
    // Bound encoded JSON before allocating decoded images. Error bodies
    // have a separate small cap and are never returned verbatim.
    let cap = if status.is_success() {
        params.count() * super::media::MAX_IMAGE_BYTES.div_ceil(3) * 4 + 1024 * 1024
    } else {
        64 * 1024
    };
    if response.content_length().is_some_and(|n| n > cap as u64) {
        return Err(unknown());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unknown())? {
        if chunk.len() > cap.saturating_sub(bytes.len()) {
            return Err(unknown());
        }
        bytes.extend_from_slice(&chunk);
    }
    let mut value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    drop(bytes);
    if status.is_success() {
        if native && value.is_object() {
            let data: Vec<_> = value
                .get_mut("candidates")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
                .flat_map(|c| {
                    c.pointer_mut("/content/parts")
                        .and_then(Value::as_array_mut)
                        .into_iter()
                        .flatten()
                })
                .filter(|p| p["thought"] != true && p["inlineData"]["data"].is_string())
                .map(|p| json!({"b64_json":p["inlineData"]["data"].take()}))
                .collect();
            let usage = value["usageMetadata"].take();
            value = json!({"data":data,"usage":usage});
        }
        if value.get("svg_usage").is_some_and(Value::is_object) && value["usage"].is_object() {
            value["usage"]["svg_usage"] = value["svg_usage"].take();
        }
        return value
            .is_object()
            .then_some(Response {
                value,
                receipt: receipt.clone(),
            })
            .ok_or_else(unknown);
    }
    let upstream = value["error"]["code"]
        .as_str()
        .or(value["error"]["type"].as_str())
        .unwrap_or("");
    let code = match status.as_u16() {
        401 => "assistant_key_rejected",
        402 => CREDITS,
        429 => "assistant_rate_limited",
        400..=499
            if upstream.contains("moderation") || upstream == "image_generation_user_error" =>
        {
            SAFETY
        }
        400..=499 => INVALID,
        _ => UNKNOWN,
    };
    Err(Failure {
        receipt: Some(receipt),
        detail: value["error"]["message"].as_str().map(|message| {
            super::host::scrub_detail(message, &[key.to_owned()])
                .chars()
                .take(2000)
                .collect()
        }),
        code: code.into(),
        unbilled: status.is_client_error(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::media::{CREDITS, INVALID, SAFETY};
    use super::*;
    use serde_json::json;
    use wiremock::{
        matchers::{body_json, header, method, path},
        Mock, MockServer, ResponseTemplate,
    };

    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn response_receipt_keeps_header_identity_even_when_body_is_invalid_or_refused() {
        let server = MockServer::start().await;
        for (status, body) in [(200, "broken"), (429, "{}"), (200, "{}")] {
            server.reset().await;
            Mock::given(method("POST"))
                .respond_with(
                    ResponseTemplate::new(status)
                        .insert_header("x-ofox-request-id", "req_image_1")
                        .set_body_string(body),
                )
                .mount(&server)
                .await;
            let result = request(
                &client(),
                &server.uri(),
                "synthetic-key",
                "test/image",
                "square",
                &ImageRequest::default(),
                None,
            )
            .await;
            let receipt = match &result {
                Ok(value) => &value.receipt,
                Err(error) => error
                    .receipt
                    .as_ref()
                    .expect("received headers survive a failed body"),
            };
            assert_eq!(receipt.request_id.as_deref(), Some("req_image_1"));
            assert_eq!(
                receipt.request_id_source.as_deref(),
                Some("x-ofox-request-id")
            );
            assert_eq!(receipt.http_status, status);
        }
    }

    #[tokio::test]
    async fn standard_image_route_forwards_enumerated_geometry() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/images/generations"))
            .and(header("authorization", "Bearer synthetic"))
            .and(body_json(json!({"prompt":"test","model":"test/image","resolution":"1K","aspect_ratio":"4:3"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(&server).await;
        let params = ImageRequest {
            resolution: Some("1K".into()),
            aspect_ratio: Some("4:3".into()),
            ..Default::default()
        };
        request(
            &client(),
            &server.uri(),
            "synthetic",
            "test/image",
            "test",
            &params,
            None,
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn native_banana_generation_and_edit_preserve_selected_geometry() {
        let server = MockServer::start().await;
        let model = "google/gemini-nano-banana-3";
        let response = json!({"candidates":[{"content":{"parts":[{"text":"caption"},{"inlineData":{"mimeType":"image/png","data":"iVBORw0KGgo="}}]}}],
            "usageMetadata":{"promptTokenCount":2,"candidatesTokenCount":1000}});
        Mock::given(method("POST"))
            .and(path(format!(
                "/gemini/v1beta/models/{model}:generateContent"
            )))
            .and(header("x-goog-api-key", "synthetic"))
            .respond_with(ResponseTemplate::new(200).set_body_json(response))
            .expect(2)
            .mount(&server)
            .await;
        let file = InputImage {
            name: "input.png".into(),
            mime: "image/png".into(),
            bytes: vec![1, 2, 3],
        };
        let params = ImageRequest {
            resolution: Some("4K".into()),
            aspect_ratio: Some("16:9".into()),
            ..Default::default()
        };
        for input in [None, Some(&file)] {
            let result = request(
                &client(),
                &server.uri(),
                "synthetic",
                model,
                "a cat",
                &params,
                input,
            )
            .await
            .unwrap();
            assert_eq!(result["usage"]["promptTokenCount"], 2);
            assert_eq!(super::super::media::decode(&result, 1).unwrap()[0].0, "png");
        }
        let requests = server.received_requests().await.unwrap();
        for (i, req) in requests.iter().enumerate() {
            assert!(!req.headers.contains_key("Authorization"));
            let payload: Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(
                payload["generationConfig"],
                json!({"responseModalities":["IMAGE"],"imageConfig":{"imageSize":"4K","aspectRatio":"16:9"}})
            );
            assert_eq!(
                payload["contents"][0]["parts"].as_array().unwrap().len(),
                i + 1
            );
            assert!(payload.get("size").is_none());
            if i == 1 {
                assert_eq!(
                    payload["contents"][0]["parts"][1]["inlineData"]["data"],
                    "AQID"
                );
            }
        }
    }

    #[tokio::test]
    async fn svg_returns_static_bytes_and_both_usage_records() {
        let server = MockServer::start().await;
        let model = "openai/gpt-image-2.6-flare";
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0"/></svg>"#;
        let response = json!({"data":[{"b64_json":base64::engine::general_purpose::STANDARD.encode(svg)}],
            "usage":{"input_tokens":4,"output_tokens":800},"svg_usage":{"input_tokens":200,"output_tokens":700}});
        Mock::given(method("POST")).and(path("/v1/images/generations"))
            .and(body_json(json!({"model":model,"prompt":"logo","output_format":"svg","n":1,"svg":{"model":"gpt-6.1-sol"},"complexity":"low"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(response)).expect(1).mount(&server).await;
        let params = ImageRequest {
            output_format: Some("svg".into()),
            svg_model: Some("gpt-6.1-sol".into()),
            complexity: Some("low".into()),
            n: Some(1),
            ..Default::default()
        };
        let result = request(
            &client(),
            &server.uri(),
            "synthetic",
            model,
            "logo",
            &params,
            None,
        )
        .await
        .unwrap();
        assert_eq!(result["usage"]["svg_usage"]["output_tokens"], 700);
        assert_eq!(
            super::super::media::decode(&result, 1).unwrap(),
            vec![("svg".into(), svg.to_vec())]
        );
    }

    #[tokio::test]
    async fn generation_sends_only_explicit_parameters_and_gateway_auth() {
        let server = MockServer::start().await;
        let result = json!({"data":[{"b64_json":"fixture"}],"usage":{"output_tokens":250}});
        Mock::given(method("POST")).and(path("/v1/images/generations"))
            .and(header("Authorization", "Bearer synthetic-test-key"))
            .and(body_json(json!({"model":"test/image","prompt":"blue square","size":"1024x1024","quality":"low","n":2})))
            .respond_with(ResponseTemplate::new(200).set_body_json(&result)).expect(1).mount(&server).await;
        let params = ImageRequest {
            size: Some("1024x1024".into()),
            quality: Some("low".into()),
            n: Some(2),
            ..Default::default()
        };
        assert_eq!(
            request(
                &client(),
                &server.uri(),
                "synthetic-test-key",
                "test/image",
                "blue square",
                &params,
                None
            )
            .await
            .unwrap(),
            result
        );
        let requests = server.received_requests().await.unwrap();
        assert!(!String::from_utf8_lossy(&requests[0].body).contains("synthetic-test-key"));
    }

    #[tokio::test]
    async fn edits_upload_bytes_as_multipart_without_local_paths() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/images/edits"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data":[]})))
            .expect(1)
            .mount(&server)
            .await;
        let input = InputImage {
            name: "input.png".into(),
            mime: "image/png".into(),
            bytes: b"\x89PNG\r\n\x1a\nfixture".to_vec(),
        };
        request(
            &client(),
            &server.uri(),
            "synthetic-test-key",
            "test/image",
            "green square",
            &ImageRequest::default(),
            Some(&input),
        )
        .await
        .unwrap();
        let calls = server.received_requests().await.unwrap();
        let body = String::from_utf8_lossy(&calls[0].body);
        for part in [
            "name=\"model\"",
            "test/image",
            "name=\"prompt\"",
            "green square",
            "name=\"image\"; filename=\"input.png\"",
            "Content-Type: image/png",
            "fixture",
        ] {
            assert!(body.contains(part), "missing multipart field {part}");
        }
        assert!(!body.contains("name=\"n\""));
    }

    #[tokio::test]
    async fn refusal_codes_never_replay_and_ambiguous_success_is_unknown() {
        for (status, upstream, code, unbilled) in [
            (401, "invalid_api_key", "assistant_key_rejected", true),
            (402, "insufficient_quota", CREDITS, true),
            (400, "moderation_blocked", SAFETY, true),
            (400, "image_generation_user_error", SAFETY, true),
            (400, "endpoint_not_supported", INVALID, true),
            (500, "server_error", UNKNOWN, false),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(status).set_body_json(
                    json!({"error":{"code":upstream,"message":"provider refusal: synthetic-test-key"}}),
                ))
                .expect(1)
                .mount(&server)
                .await;
            let error = request(
                &client(),
                &server.uri(),
                "synthetic-test-key",
                "test/image",
                "blue square",
                &ImageRequest::default(),
                None,
            )
            .await
            .unwrap_err();
            assert_eq!((error.code.as_str(), error.unbilled), (code, unbilled));
            let detail = error.detail.as_deref().expect("safe provider diagnostic");
            assert!(detail.starts_with("provider refusal:"));
            assert!(!detail.contains("synthetic-test-key"));
        }
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string("broken JSON"))
            .expect(1)
            .mount(&server)
            .await;
        let error = request(
            &client(),
            &server.uri(),
            "synthetic-test-key",
            "test/image",
            "blue square",
            &ImageRequest::default(),
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, UNKNOWN);
        assert!(!error.unbilled);
    }

    #[tokio::test]
    async fn redirect_is_not_followed_or_retried() {
        let origin = MockServer::start().await;
        let target = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(307).insert_header("Location", target.uri()))
            .expect(1)
            .mount(&origin)
            .await;
        let error = request(
            &crate::proxy::http_client::assistant_media_client().unwrap(),
            &origin.uri(),
            "synthetic-test-key",
            "test/image",
            "blue square",
            &ImageRequest::default(),
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, UNKNOWN);
        assert_eq!(target.received_requests().await.unwrap().len(), 0);
    }
    /// Explicit opt-in only: one low-quality image and one edit, never video.
    /// Inject the test key with the approved vault command substitution.
    #[tokio::test]
    #[ignore = "paid image smoke test; requires explicit opt-in and a test key"]
    async fn live_image_generation_and_edit() {
        use super::super::{catalog, media};
        use rust_decimal::Decimal;
        assert_eq!(
            std::env::var("OFOX_ASSISTANT_LIVE_IMAGES").as_deref(),
            Ok("1")
        );
        let key = std::env::var("OFOX_ASSISTANT_LIVE_KEY").expect("test key injection required");
        let apex = std::env::var("OFOX_ASSISTANT_LIVE_APEX").unwrap_or_else(|_| "ofox.ai".into());
        let gateway = crate::ofox_apex::gateway_base_for(&apex).expect("known apex");
        assert!(gateway.starts_with("https://"));
        let output = std::path::PathBuf::from(
            std::env::var("OFOX_ASSISTANT_LIVE_OUTPUT").expect("private output directory required"),
        );
        crate::config::create_private_dir_all(&output).unwrap();
        let client = crate::proxy::http_client::assistant_media_client().unwrap();
        let models = catalog::fetch_models(&apex, catalog::Source::V1)
            .await
            .unwrap();
        let model = models
            .iter()
            .find(|m| m.id == "openai/gpt-image-2")
            .expect("live model listed");
        let caps = model.image.as_ref().expect("image capabilities");
        async fn spend(client: &reqwest::Client, gateway: &str, key: &str) -> Option<Decimal> {
            let response = client
                .get(format!("{gateway}/v1/user/balance"))
                .bearer_auth(key)
                .send()
                .await
                .ok()?;
            if !response.status().is_success() {
                return None;
            }
            let value: Value = response.json().await.ok()?;
            value["used"].as_number()?.to_string().parse().ok()
        }
        let params = ImageRequest {
            size: Some("1024x1024".into()),
            quality: Some("low".into()),
            ..Default::default()
        };
        let mut input = None;
        let mut reports = vec![];
        for (label, prompt) in [
            (
                "generate",
                "A plain blue square centered on a white background, no text.",
            ),
            (
                "edit",
                "Change the blue square to red, keeping everything else unchanged.",
            ),
        ] {
            let before = spend(&client, &gateway, &key).await;
            let result = request(
                &client,
                &gateway,
                &key,
                &model.id,
                prompt,
                &params,
                input.as_ref(),
            )
            .await
            .expect("image request failed; no automatic replay");
            let images = media::decode(&result, 1).unwrap();
            let estimate = media::cost(caps, &result["usage"], images.len(), input.is_some());
            let after = spend(&client, &gateway, &key).await;
            let observed = after.zip(before).and_then(|(a, b)| a.checked_sub(b));
            let (ext, bytes) = images.into_iter().next().unwrap();
            crate::config::atomic_write_with(
                &output.join(format!("{label}.{ext}")),
                &bytes,
                crate::config::AtomicOpts { mode: Some(0o600) },
            )
            .unwrap();
            let report = json!({"step":label,"apex":apex,"model":model.id,"imageBytes":bytes.len(),"inputTokens":result["usage"]["input_tokens"].as_u64(),"imageInputTokens":result["usage"]["input_tokens_details"]["image_tokens"].as_u64(),"outputTokens":result["usage"]["output_tokens"].as_u64(),"computedCostUsd":estimate.map(|n|n.normalize().to_string()),"observedSpendDeltaUsd":observed.map(|n|n.normalize().to_string())});
            println!("{report}");
            reports.push(report);
            input = Some(InputImage {
                name: format!("input.{ext}"),
                mime: super::super::attachments::mime_type(&ext).unwrap().into(),
                bytes,
            });
        }
        crate::config::atomic_write_with(
            &output.join("report.json"),
            &serde_json::to_vec_pretty(&reports).unwrap(),
            crate::config::AtomicOpts { mode: Some(0o600) },
        )
        .unwrap();
    }
}
