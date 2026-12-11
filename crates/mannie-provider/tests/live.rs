//! Live conformance (V8): the scenarios of the fixtures, run against a real
//! server that `MANNIE_LIVE_*` variables name. The tests are ignored unless
//! run on purpose: `task provider:live` runs them, and the provider-live
//! workflow runs them every night for each server that its secrets name.
//!
//! | Variable                         | Meaning                                                                  |
//! | -------------------------------- | ------------------------------------------------------------------------ |
//! | `MANNIE_LIVE_SERVER`             | `open_ai`, `open_router`, `vllm`, `sglang`, `lm_studio`, `ollama`, `other` |
//! | `MANNIE_LIVE_INTERFACE`          | `responses`, `chat_completions`, `embeddings` or `rerank`                |
//! | `MANNIE_LIVE_BASE_URL`           | The server's base URL                                                    |
//! | `MANNIE_LIVE_MODEL`              | The model                                                                |
//! | `MANNIE_LIVE_API_KEY`            | The credential, if the server needs one                                  |
//! | `MANNIE_LIVE_REASONING_EFFORT`   | An effort such as `low`, for the reasoning scenarios                     |
//! | `MANNIE_LIVE_CONTEXT_WINDOW`     | The model's context window, for the overflow scenario                    |
//! | `MANNIE_LIVE_SERVER_VERSION`     | The server's version, for the fixtures' manifests                        |
//! | `MANNIE_LIVE_IMAGES`             | `1` when the model reads images, for the image scenarios                 |
//! | `MANNIE_LIVE_EMBEDDINGS_BASE_URL` | Optional embeddings server URL (falls back to `MANNIE_LIVE_BASE_URL`)   |
//! | `MANNIE_LIVE_EMBEDDINGS_MODEL`   | Optional embeddings model to test alongside or without a chat server     |
//! | `MANNIE_LIVE_EMBEDDINGS_API_KEY` | Optional embeddings credential (falls back to `MANNIE_LIVE_API_KEY`)     |
//! | `MANNIE_LIVE_QUERY_PREFIX`       | Optional query prefix prepended to embedding query inputs                |
//! | `MANNIE_LIVE_DOCUMENT_PREFIX`    | Optional document prefix prepended to embedding document inputs          |
//! | `MANNIE_LIVE_RERANK_BASE_URL`    | Optional rerank server URL (falls back to `MANNIE_LIVE_BASE_URL`)        |
//! | `MANNIE_LIVE_RERANK_MODEL`       | Optional rerank model to test alongside or without a chat server         |
//! | `MANNIE_LIVE_RERANK_API_KEY`     | Optional rerank credential (falls back to `MANNIE_LIVE_API_KEY`)         |
//! | `MANNIE_RECORD_FIXTURES`         | `1` writes each scenario as a recorded fixture                           |
//!
//! Recording never writes a file that contains the credential.

#![cfg(test)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_util::StreamExt;
use mannie_provider::testing::{Exchange, RecordingProxy};
use mannie_provider::{
    Content, HttpClient, ImageInput, Message, ModelList, ModelRequest, ProviderError,
    ProviderEvent, ProviderRegistry, Role, SearchTarget, TOOL_PROMPT, Target, ToolChoice,
    ToolDefinition, embed, list_models, quirks_for, rerank,
};
use mannie_types::clock::{Clock, SystemClock};
use mannie_types::images::{ImageBytes, ImageFormat};
use mannie_types::provider::{ApiInterface, ReasoningEffort, ServerKind};
use mannie_types::run::{FinishReason, RunFailure};
use mannie_types::secret::Secret;
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};

/// Which API interface `MANNIE_LIVE_INTERFACE` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LiveInterface {
    Responses,
    ChatCompletions,
    Embeddings,
    Rerank,
}

/// Configuration for a live chat server.
struct LiveChat {
    interface: ApiInterface,
    base_url: Url,
    model: String,
    credential: Option<Secret>,
    effort: ReasoningEffort,
    context_window: Option<u32>,
    images: bool,
}

/// Configuration for a live embedding or rerank search server (ADR-0047).
struct LiveSearch {
    base_url: Url,
    model: String,
    credential: Option<Secret>,
    query_prefix: String,
    document_prefix: String,
}

/// The live servers, as the environment names them.
struct Live {
    server: ServerKind,
    server_version: Option<String>,
    record: bool,
    chat: Option<LiveChat>,
    embeddings: Option<LiveSearch>,
    rerank: Option<LiveSearch>,
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

fn env_raw(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

impl Live {
    fn from_environment() -> Option<Self> {
        let server: ServerKind =
            serde_json::from_value(json!(env_var("MANNIE_LIVE_SERVER")?)).ok()?;
        let interface: LiveInterface = serde_json::from_value(json!(
            env_var("MANNIE_LIVE_INTERFACE").unwrap_or_else(|| "chat_completions".to_owned())
        ))
        .ok()?;
        let base_url = env_var("MANNIE_LIVE_BASE_URL").and_then(|url| Url::parse(&url).ok());
        let model = env_var("MANNIE_LIVE_MODEL");
        let credential = env_var("MANNIE_LIVE_API_KEY").map(Secret::new);
        let query_prefix = env_raw("MANNIE_LIVE_QUERY_PREFIX");
        let document_prefix = env_raw("MANNIE_LIVE_DOCUMENT_PREFIX");

        let chat = match interface {
            LiveInterface::Responses => Some(ApiInterface::Responses),
            LiveInterface::ChatCompletions => Some(ApiInterface::ChatCompletions),
            LiveInterface::Embeddings | LiveInterface::Rerank => None,
        }
        .and_then(|chat_interface| {
            let effort = env_var("MANNIE_LIVE_REASONING_EFFORT")
                .and_then(|effort| serde_json::from_value(json!(effort)).ok())
                .unwrap_or_default();
            Some(LiveChat {
                interface: chat_interface,
                base_url: base_url.clone()?,
                model: model.clone()?,
                credential: credential.clone(),
                effort,
                context_window: env_var("MANNIE_LIVE_CONTEXT_WINDOW")
                    .and_then(|text| text.parse().ok()),
                images: env_var("MANNIE_LIVE_IMAGES").as_deref() == Some("1"),
            })
        });

        let embeddings = if interface == LiveInterface::Embeddings {
            Some(LiveSearch {
                base_url: base_url.clone()?,
                model: model.clone()?,
                credential: credential.clone(),
                query_prefix,
                document_prefix,
            })
        } else {
            env_var("MANNIE_LIVE_EMBEDDINGS_MODEL").and_then(|embed_model| {
                let embed_url = env_var("MANNIE_LIVE_EMBEDDINGS_BASE_URL")
                    .and_then(|url| Url::parse(&url).ok())
                    .or_else(|| base_url.clone())?;
                let embed_key = env_var("MANNIE_LIVE_EMBEDDINGS_API_KEY")
                    .map(Secret::new)
                    .or_else(|| credential.clone());
                Some(LiveSearch {
                    base_url: embed_url,
                    model: embed_model,
                    credential: embed_key,
                    query_prefix,
                    document_prefix,
                })
            })
        };

        let rerank = if interface == LiveInterface::Rerank {
            Some(LiveSearch {
                base_url: base_url?,
                model: model?,
                credential,
                query_prefix: String::new(),
                document_prefix: String::new(),
            })
        } else {
            env_var("MANNIE_LIVE_RERANK_MODEL").and_then(|rerank_model| {
                let rerank_url = env_var("MANNIE_LIVE_RERANK_BASE_URL")
                    .and_then(|url| Url::parse(&url).ok())
                    .or_else(|| base_url.clone())?;
                let rerank_key = env_var("MANNIE_LIVE_RERANK_API_KEY")
                    .map(Secret::new)
                    .or_else(|| credential.clone());
                Some(LiveSearch {
                    base_url: rerank_url,
                    model: rerank_model,
                    credential: rerank_key,
                    query_prefix: String::new(),
                    document_prefix: String::new(),
                })
            })
        };

        let has_any = chat.is_some() || embeddings.is_some() || rerank.is_some();
        if !has_any {
            return None;
        }

        Some(Self {
            server,
            server_version: env_var("MANNIE_LIVE_SERVER_VERSION"),
            record: env_var("MANNIE_RECORD_FIXTURES").as_deref() == Some("1"),
            chat,
            embeddings,
            rerank,
        })
    }
}

impl LiveChat {
    fn request(
        &self,
        prompt: &str,
        max_output_tokens: u32,
        effort: ReasoningEffort,
    ) -> ModelRequest {
        ModelRequest {
            model: self.model.clone(),
            instructions: String::new(),
            messages: vec![Message::text(Role::User, prompt)],
            max_output_tokens,
            reasoning_effort: effort,
            tools: Vec::new(),
            tool_choice: ToolChoice::Auto,
        }
    }
}

/// The most tools that a run offers in one request
/// (crates/mannie-runtime/src/calls.rs, `MAX_REQUEST_TOOLS`).
const MANY_TOOLS: usize = 128;

/// The tool of the tool scenarios, as the provider test offers it.
fn status_tool() -> ToolDefinition {
    ToolDefinition {
        name: "report_status".to_owned(),
        description: "Reports the status of the test.".to_owned(),
        parameters: json!({
            "type": "object",
            "properties": {
                "status": { "type": "string", "description": "The status to report." },
            },
            "required": ["status"],
            "additionalProperties": false,
        }),
        strict: true,
    }
}

/// What one call produced.
#[derive(Debug, Default)]
struct Outcome {
    events: Vec<ProviderEvent>,
    error: Option<ProviderError>,
}

impl Outcome {
    fn text(&self) -> String {
        self.events
            .iter()
            .filter_map(|event| match event {
                ProviderEvent::TextDelta(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn finish(&self) -> Option<FinishReason> {
        self.events.iter().find_map(|event| match event {
            ProviderEvent::Finished(reason) => Some(*reason),
            _ => None,
        })
    }

    fn item(&self) -> Option<String> {
        self.events.iter().find_map(|event| match event {
            ProviderEvent::ProviderItem(item) => Some(item.clone()),
            _ => None,
        })
    }

    fn tool_call(&self) -> Option<(String, String, String)> {
        self.events.iter().find_map(|event| match event {
            ProviderEvent::ToolCall {
                call_id,
                name,
                arguments,
            } => Some((call_id.clone(), name.clone(), arguments.clone())),
            _ => None,
        })
    }
}

/// Writes recorded fixture files, refusing to write anything if any file
/// contains `credential`.
fn write_recorded_files(
    server: ServerKind,
    scenario: &str,
    manifest: &Value,
    exchange: &Exchange,
    credential: Option<&Secret>,
) {
    let folder = fixture_folder(server, scenario);
    let headers: serde_json::Map<String, Value> = exchange
        .headers
        .iter()
        .map(|(name, value)| (name.clone(), json!(value)))
        .collect();
    let response = json!({ "status": exchange.status, "headers": headers });
    let is_stream = exchange
        .headers
        .iter()
        .any(|(name, value)| name == "content-type" && value.starts_with("text/event-stream"));
    let body_name = if is_stream { "body.sse" } else { "body.json" };
    let files: [(&str, Vec<u8>); 4] = [
        ("manifest.json", pretty(manifest)),
        ("response.json", pretty(&response)),
        (body_name, exchange.body.clone()),
        ("request.json", exchange.request.body.clone()),
    ];
    for (name, bytes) in &files {
        if let Some(credential) = credential {
            let secret = credential.expose().as_bytes();
            let leaks = bytes.windows(secret.len()).any(|window| window == secret);
            assert!(
                !leaks,
                "{name} of {scenario} contains the credential; nothing was written"
            );
        }
    }
    std::fs::create_dir_all(&folder).unwrap();
    for (name, bytes) in files {
        std::fs::write(folder.join(name), bytes).unwrap();
    }
    println!("recorded {}", folder.display());
}

fn recorded_today() -> String {
    time::OffsetDateTime::from_unix_timestamp(SystemClock.now().as_millis() / 1000)
        .unwrap()
        .date()
        .to_string()
}

struct ChatRunner<'a> {
    live: &'a Live,
    chat: &'a LiveChat,
    client: &'a HttpClient,
    registry: &'a ProviderRegistry,
}

impl ChatRunner<'_> {
    async fn call(
        &self,
        base_url: &Url,
        credential: Option<Secret>,
        request: ModelRequest,
    ) -> Outcome {
        let adapter = self.registry.adapter(self.chat.interface).unwrap();
        let target = Target {
            base_url: base_url.clone(),
            credential,
            quirks: quirks_for(self.chat.interface, Some(self.live.server)),
        };
        let mut stream = adapter.stream(&target, request);
        let mut outcome = Outcome::default();
        while let Some(item) = stream.next().await {
            match item {
                Ok(event) => outcome.events.push(event),
                Err(error) => {
                    outcome.error = Some(error);
                    break;
                }
            }
        }
        outcome
    }

    /// Runs a scenario through the recording proxy when recording, and
    /// directly otherwise.
    async fn scenario(
        &self,
        name: &str,
        credential: Option<Secret>,
        request: ModelRequest,
    ) -> Outcome {
        if !self.live.record {
            return self.call(&self.chat.base_url, credential, request).await;
        }
        let proxy = RecordingProxy::start(self.chat.base_url.clone())
            .await
            .unwrap();
        let outcome = self
            .call(&proxy.base_url(), credential, request.clone())
            .await;
        let exchange = proxy
            .exchanges()
            .pop()
            .expect("the proxy forwarded the call");
        self.write_fixture(name, &request, &exchange);
        outcome
    }

    fn write_fixture(&self, scenario: &str, request: &ModelRequest, exchange: &Exchange) {
        let messages: Vec<Value> = request.messages.iter().map(manifest_message).collect();
        let manifest = json!({
            "server": self.live.server,
            "serverVersion": self.live.server_version,
            "interface": self.chat.interface,
            "provenance": "recorded",
            "recordedOn": recorded_today(),
            "request": {
                "model": request.model,
                "instructions": request.instructions,
                "messages": messages,
                "maxOutputTokens": request.max_output_tokens,
                "reasoningEffort": request.reasoning_effort,
                "tools": request.tools.iter().map(|tool| json!({
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                })).collect::<Vec<_>>(),
                "toolChoice": match request.tool_choice {
                    ToolChoice::Auto => "auto",
                    ToolChoice::None => "none",
                },
            },
        });
        write_recorded_files(
            self.live.server,
            scenario,
            &manifest,
            exchange,
            self.chat.credential.as_ref(),
        );
    }
}

struct SearchRunner<'a> {
    live: &'a Live,
    client: &'a HttpClient,
}

impl SearchRunner<'_> {
    async fn embed_scenario(
        &self,
        search: &LiveSearch,
        scenario: &str,
        model: &str,
        credential: Option<Secret>,
        inputs: &[String],
    ) -> Result<Vec<Vec<f32>>, ProviderError> {
        let make_target = |base_url: Url| SearchTarget {
            base_url,
            model: model.to_owned(),
            credential: credential.clone(),
        };
        if !self.live.record {
            return embed(self.client, &make_target(search.base_url.clone()), inputs).await;
        }
        let proxy = RecordingProxy::start(search.base_url.clone())
            .await
            .unwrap();
        let outcome = embed(self.client, &make_target(proxy.base_url()), inputs).await;
        let exchange = proxy
            .exchanges()
            .pop()
            .expect("the proxy forwarded the call");
        let manifest = json!({
            "server": self.live.server,
            "serverVersion": self.live.server_version,
            "interface": "embeddings",
            "provenance": "recorded",
            "recordedOn": recorded_today(),
            "request": {
                "model": model,
                "inputs": inputs,
            },
        });
        write_recorded_files(
            self.live.server,
            scenario,
            &manifest,
            &exchange,
            search.credential.as_ref(),
        );
        outcome
    }

    async fn rerank_scenario(
        &self,
        search: &LiveSearch,
        scenario: &str,
        model: &str,
        credential: Option<Secret>,
        query: &str,
        documents: &[String],
    ) -> Result<Vec<f32>, ProviderError> {
        let make_target = |base_url: Url| SearchTarget {
            base_url,
            model: model.to_owned(),
            credential: credential.clone(),
        };
        if !self.live.record {
            return rerank(
                self.client,
                &make_target(search.base_url.clone()),
                query,
                documents,
            )
            .await;
        }
        let proxy = RecordingProxy::start(search.base_url.clone())
            .await
            .unwrap();
        let outcome = rerank(
            self.client,
            &make_target(proxy.base_url()),
            query,
            documents,
        )
        .await;
        let exchange = proxy
            .exchanges()
            .pop()
            .expect("the proxy forwarded the call");
        let manifest = json!({
            "server": self.live.server,
            "serverVersion": self.live.server_version,
            "interface": "rerank",
            "provenance": "recorded",
            "recordedOn": recorded_today(),
            "request": {
                "model": model,
                "query": query,
                "documents": documents,
            },
        });
        write_recorded_files(
            self.live.server,
            scenario,
            &manifest,
            &exchange,
            search.credential.as_ref(),
        );
        outcome
    }

    async fn check_embeddings(&self, search: &LiveSearch) {
        let inputs = vec![
            format!(
                "{}Mannie checks that this server embeds text.",
                search.query_prefix
            ),
            format!("{}On a clear day, the sky is blue.", search.document_prefix),
        ];
        let vectors = self
            .embed_scenario(
                search,
                "search_embeddings",
                &search.model,
                search.credential.clone(),
                &inputs,
            )
            .await
            .expect("live embeddings call succeeded");
        assert_eq!(vectors.len(), 2, "embeddings: vector count");
        assert!(!vectors[0].is_empty(), "embeddings: empty vector");
        assert_eq!(
            vectors[0].len(),
            vectors[1].len(),
            "embeddings: ragged dimensions"
        );
        println!("embeddings ok: {} dimensions", vectors[0].len());

        let unknown = self
            .embed_scenario(
                search,
                "search_embeddings_unknown_model",
                "mannie-unknown-model",
                search.credential.clone(),
                &inputs[..1],
            )
            .await;
        if let Err(error) = &unknown {
            assert!(
                matches!(error, ProviderError::Permanent(_)),
                "embeddings unknown model: {error:?}"
            );
        } else {
            // Single-model servers such as llama.cpp ignore the model name.
            println!("embeddings unknown model ignored by server");
        }

        if search.credential.is_some() {
            let invalid = self
                .embed_scenario(
                    search,
                    "search_embeddings_invalid_key",
                    &search.model,
                    Some(Secret::new("sk-mannie-invalid-0000000000000000".to_owned())),
                    &inputs[..1],
                )
                .await;
            assert_eq!(
                invalid,
                Err(ProviderError::Permanent(RunFailure::InvalidCredential)),
                "embeddings invalid key"
            );
        }

        let listed = list_models(self.client, &search.base_url, search.credential.as_ref()).await;
        assert!(
            matches!(listed, ModelList::Listed(_) | ModelList::Unavailable),
            "embeddings models: {listed:?}"
        );
    }

    async fn check_rerank(&self, search: &LiveSearch) {
        let query = "What color is the sky on a clear day?";
        let documents = vec![
            "On a clear day, the sky is blue.".to_owned(),
            "Bread needs flour, water, salt and yeast.".to_owned(),
        ];
        let scores = self
            .rerank_scenario(
                search,
                "search_rerank",
                &search.model,
                search.credential.clone(),
                query,
                &documents,
            )
            .await
            .expect("live rerank call succeeded");
        assert_eq!(scores.len(), 2, "rerank: score count");
        assert!(
            scores.iter().all(|score| (0.0..=1.0).contains(score)),
            "rerank scores out of range: {scores:?}"
        );
        assert!(
            scores[0] > scores[1],
            "rerank expected answering passage ({}) > unrelated ({})",
            scores[0],
            scores[1]
        );
        println!("rerank ok: answering={} unrelated={}", scores[0], scores[1]);

        if search.credential.is_some() {
            let invalid = self
                .rerank_scenario(
                    search,
                    "search_rerank_invalid_key",
                    &search.model,
                    Some(Secret::new("sk-mannie-invalid-0000000000000000".to_owned())),
                    query,
                    &documents,
                )
                .await;
            assert_eq!(
                invalid,
                Err(ProviderError::Permanent(RunFailure::InvalidCredential)),
                "rerank invalid key"
            );
        }

        let listed = list_models(self.client, &search.base_url, search.credential.as_ref()).await;
        assert!(
            matches!(listed, ModelList::Listed(_) | ModelList::Unavailable),
            "rerank models: {listed:?}"
        );
    }
}

/// A message of a request as a fixture's manifest records it.
fn manifest_message(message: &Message) -> Value {
    let role = match message.role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    };
    let mut entry = json!({ "role": role });
    let mut calls = Vec::new();
    let mut results = Vec::new();
    let mut images = Vec::new();
    for content in &message.content {
        match content {
            Content::Text(text) => entry["text"] = json!(text),
            Content::Image(image) => images.push(json!({
                "format": image.format,
                "width": image.width,
                "height": image.height,
                "data": BASE64.encode(image.data.as_slice()),
            })),
            Content::ProviderItem(item) => {
                entry["item"] = serde_json::from_str(item).unwrap();
            }
            Content::ToolCall {
                call_id,
                name,
                arguments,
            } => calls.push(json!({ "callId": call_id, "name": name, "arguments": arguments })),
            Content::ToolResult {
                call_id, output, ..
            } => {
                results.push(json!({ "callId": call_id, "output": output }));
            }
        }
    }
    if !calls.is_empty() {
        entry["toolCalls"] = json!(calls);
    }
    if !results.is_empty() {
        entry["toolResults"] = json!(results);
    }
    if !images.is_empty() {
        entry["images"] = json!(images);
    }
    entry
}

/// A PNG of one color, with its pixels in stored deflate blocks, so that the
/// test needs no image encoder.
fn solid_png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    // Each row starts with its filter type, 0 for none.
    let mut row = vec![0];
    row.extend(rgb.repeat(usize::try_from(width).unwrap()));
    let raw = row.repeat(usize::try_from(height).unwrap());
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (index, block) in blocks.iter().enumerate() {
        let last = u8::from(index + 1 == blocks.len());
        let length = u16::try_from(block.len()).unwrap();
        zlib.push(last);
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    for (kind, data) in [(*b"IHDR", header), (*b"IDAT", zlib), (*b"IEND", Vec::new())] {
        png.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        let mut chunk = kind.to_vec();
        chunk.extend_from_slice(&data);
        png.extend_from_slice(&chunk);
        png.extend_from_slice(&crc32(&chunk).to_be_bytes());
    }
    png
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for byte in bytes {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn pretty(value: &Value) -> Vec<u8> {
    let mut text = serde_json::to_string_pretty(value).unwrap();
    text.push('\n');
    text.into_bytes()
}

fn fixture_folder(server: ServerKind, scenario: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(server.as_str())
        .join(scenario)
}

impl ChatRunner<'_> {
    async fn check_text_and_length(&self) {
        let live = self.chat;
        let text = self
            .scenario(
                "text",
                live.credential.clone(),
                live.request("Reply with the single word: ready", 2_048, live.effort),
            )
            .await;
        assert_eq!(text.error, None, "text");
        assert!(!text.text().trim().is_empty(), "text: no answer");
        assert_eq!(text.finish(), Some(FinishReason::Stop), "text");

        let length = self
            .scenario(
                "length",
                live.credential.clone(),
                live.request(
                    "Count from 1 to 300, separated by spaces.",
                    16,
                    ReasoningEffort::ServerDefault,
                ),
            )
            .await;
        assert_eq!(length.error, None, "length");
        assert_eq!(length.finish(), Some(FinishReason::OutputLimit), "length");
    }

    async fn check_refusals(&self) {
        let live = self.chat;
        let unknown = self
            .scenario(
                "unknown_model",
                live.credential.clone(),
                ModelRequest {
                    model: "mannie-unknown-model".to_owned(),
                    ..live.request("Hello", 64, ReasoningEffort::ServerDefault)
                },
            )
            .await;
        assert!(
            matches!(unknown.error, Some(ProviderError::Permanent(_))),
            "unknown model: {:?}",
            unknown.error
        );
        if live.credential.is_some() {
            let invalid = self
                .scenario(
                    "invalid_key",
                    Some(Secret::new("sk-mannie-invalid-0000000000000000".to_owned())),
                    live.request("Hello", 64, ReasoningEffort::ServerDefault),
                )
                .await;
            assert_eq!(
                invalid.error,
                Some(ProviderError::Permanent(RunFailure::InvalidCredential)),
                "invalid key"
            );
        }
    }

    async fn check_reasoning(&self) {
        let live = self.chat;
        if live.effort.api_name().is_none() {
            return;
        }
        let question = "What is 17 times 23? Answer with the number only.";
        let reasoning = self
            .scenario(
                "reasoning",
                live.credential.clone(),
                live.request(question, 8_192, live.effort),
            )
            .await;
        assert_eq!(reasoning.error, None, "reasoning");
        let has_reasoning = reasoning.events.iter().any(|event| {
            matches!(
                event,
                ProviderEvent::ReasoningDelta(_) | ProviderEvent::ProviderItem(_)
            )
        });
        assert!(has_reasoning, "reasoning: none arrived");
        if live.interface != ApiInterface::Responses {
            return;
        }
        let item = reasoning
            .item()
            .expect("the reasoning came with an encrypted item");
        let replay = ModelRequest {
            messages: vec![
                Message::text(Role::User, question),
                Message {
                    role: Role::Assistant,
                    content: vec![Content::ProviderItem(item), Content::Text(reasoning.text())],
                },
                Message::text(Role::User, "And 18 times 23?"),
            ],
            ..live.request("", 8_192, live.effort)
        };
        let replayed = self
            .scenario("reasoning_replay", live.credential.clone(), replay)
            .await;
        assert_eq!(replayed.error, None, "reasoning replay");
    }

    async fn check_overflow(&self) {
        let live = self.chat;
        let Some(window) = live.context_window else {
            return;
        };
        let words = usize::try_from(window)
            .unwrap_or(usize::MAX / 8)
            .saturating_mul(2);
        let long = "word ".repeat(words);
        let overflow = self
            .scenario(
                "overflow",
                live.credential.clone(),
                live.request(&long, 64, ReasoningEffort::ServerDefault),
            )
            .await;
        if self.live.server == ServerKind::Ollama {
            // Ollama shortens the prompt instead of failing.
            println!("overflow on Ollama: {:?}", overflow.error);
        } else {
            assert_eq!(
                overflow.error,
                Some(ProviderError::ContextOverflow),
                "overflow"
            );
        }
    }

    /// A tool call, and the answer after its result.
    async fn check_tools(&self) {
        let live = self.chat;
        let asking = Message::text(Role::User, TOOL_PROMPT);
        let call = self
            .scenario(
                "tool_call",
                live.credential.clone(),
                ModelRequest {
                    messages: vec![asking.clone()],
                    tools: vec![status_tool()],
                    ..live.request("", 2_048, ReasoningEffort::ServerDefault)
                },
            )
            .await;
        assert_eq!(call.error, None, "tool call");
        let (call_id, name, arguments) = call.tool_call().expect("the model called the tool");
        let replay = ModelRequest {
            messages: vec![
                asking,
                Message {
                    role: Role::Assistant,
                    content: vec![Content::ToolCall {
                        call_id: call_id.clone(),
                        name,
                        arguments,
                    }],
                },
                Message {
                    role: Role::Tool,
                    content: vec![Content::ToolResult {
                        call_id,
                        output: "The status was received. Now reply with the single word: done"
                            .to_owned(),
                        images: Vec::new(),
                    }],
                },
            ],
            tools: vec![status_tool()],
            ..live.request("", 2_048, ReasoningEffort::ServerDefault)
        };
        let answered = self
            .scenario("tool_replay", live.credential.clone(), replay)
            .await;
        assert_eq!(answered.error, None, "tool replay");
    }

    /// A model that reads images answers about one (ADR-0033).
    async fn check_image(&self) {
        let live = self.chat;
        let image = Content::Image(ImageInput {
            format: ImageFormat::Png,
            width: 64,
            height: 64,
            data: ImageBytes::from(solid_png(64, 64, [220, 30, 30])),
        });
        let request = ModelRequest {
            messages: vec![Message {
                role: Role::User,
                content: vec![
                    Content::Text(
                        "What is the main color of this image? Reply with one word.".to_owned(),
                    ),
                    image,
                ],
            }],
            ..live.request("", 2_048, live.effort)
        };
        let answer = self
            .scenario("image", live.credential.clone(), request)
            .await;
        assert_eq!(answer.error, None, "image");
        assert!(!answer.text().trim().is_empty(), "image: no answer");
    }

    /// A tool's result with an image, in the placement that the interface
    /// takes: an output array on the Responses API, and a message of the
    /// owner's role after the tool messages on Chat Completions (ADR-0044,
    /// decision 6; M12 spike S6).
    async fn check_tool_image(&self) {
        let live = self.chat;
        let call_id = "call_live_image".to_owned();
        let image = ImageInput {
            format: ImageFormat::Png,
            width: 64,
            height: 64,
            data: ImageBytes::from(solid_png(64, 64, [30, 160, 40])),
        };
        let replay = ModelRequest {
            messages: vec![
                Message::text(Role::User, TOOL_PROMPT),
                Message {
                    role: Role::Assistant,
                    content: vec![Content::ToolCall {
                        call_id: call_id.clone(),
                        name: "report_status".to_owned(),
                        arguments: r#"{"status":"ready"}"#.to_owned(),
                    }],
                },
                Message {
                    role: Role::Tool,
                    content: vec![Content::ToolResult {
                        call_id,
                        output: "The status light is in the image. Reply with its main color, \
                                 in one word."
                            .to_owned(),
                        images: vec![image],
                    }],
                },
            ],
            tools: vec![status_tool()],
            ..live.request("", 2_048, live.effort)
        };
        let answer = self
            .scenario("tool_image", live.credential.clone(), replay)
            .await;
        assert_eq!(answer.error, None, "tool image");
        assert!(!answer.text().trim().is_empty(), "tool image: no answer");
    }

    /// A tool whose schema is loose, as a tool server writes one: optional
    /// properties without `null`, a free-form object and no
    /// `additionalProperties`, which strict mode would refuse (ADR-0043,
    /// decision 3; M12 spike S9).
    async fn check_loose_tool(&self) {
        let live = self.chat;
        let tool = ToolDefinition {
            name: "list_issues".to_owned(),
            description: "Lists the issues of a repository.".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "owner": { "type": "string", "description": "The repository's owner." },
                    "repository": { "type": "string", "description": "The repository's name." },
                    "labels": { "type": "array", "items": { "type": "string" } },
                    "filters": { "type": "object", "description": "Any other filters." },
                },
                "required": ["owner", "repository"],
            }),
            strict: false,
        };
        let request = ModelRequest {
            messages: vec![Message::text(
                Role::User,
                "Call the list_issues tool for the repository project of the owner example.",
            )],
            tools: vec![tool],
            ..live.request("", 2_048, ReasoningEffort::ServerDefault)
        };
        let call = self
            .scenario("loose_tool", live.credential.clone(), request)
            .await;
        assert_eq!(call.error, None, "loose tool");
        let (_call_id, name, _arguments) = call.tool_call().expect("the model called the tool");
        assert_eq!(name, "list_issues", "loose tool");
    }

    /// A request with as many tools as a run offers at most, which the
    /// server must take; a server whose context the definitions overflow
    /// says so instead (ADR-0043, decision 2; M12 spike S7).
    async fn check_many_tools(&self) {
        let live = self.chat;
        let tools = (0..MANY_TOOLS)
            .map(|index| ToolDefinition {
                name: format!("tool_{index:03}"),
                description: "Does nothing.".to_owned(),
                parameters: json!({
                    "type": "object",
                    "properties": { "note": { "type": "string" } },
                    "required": ["note"],
                    "additionalProperties": false,
                }),
                strict: true,
            })
            .collect();
        let request = ModelRequest {
            messages: vec![Message::text(
                Role::User,
                "Reply with the single word: ready",
            )],
            tools,
            ..live.request("", 2_048, ReasoningEffort::ServerDefault)
        };
        let answer = self
            .scenario("many_tools", live.credential.clone(), request)
            .await;
        assert!(
            matches!(answer.error, None | Some(ProviderError::ContextOverflow)),
            "many tools: {:?}",
            answer.error
        );
    }

    async fn check_model_list(&self) {
        let listed = list_models(
            self.client,
            &self.chat.base_url,
            self.chat.credential.as_ref(),
        )
        .await;
        assert!(
            matches!(listed, ModelList::Listed(_) | ModelList::Unavailable),
            "models: {listed:?}"
        );
    }
}

#[tokio::test]
#[ignore = "calls the live server that the MANNIE_LIVE_* variables name"]
async fn the_live_server_behaves_as_the_fixtures_say() {
    let Some(live) = Live::from_environment() else {
        panic!(
            "set MANNIE_LIVE_SERVER with MANNIE_LIVE_BASE_URL and MANNIE_LIVE_MODEL \
             (or MANNIE_LIVE_EMBEDDINGS_MODEL / MANNIE_LIVE_RERANK_MODEL)"
        );
    };
    let client = HttpClient::new(Arc::new(SystemClock)).unwrap();
    let registry = ProviderRegistry::with_builtin(&client);

    if let Some(chat) = &live.chat {
        let runner = ChatRunner {
            live: &live,
            chat,
            client: &client,
            registry: &registry,
        };
        runner.check_text_and_length().await;
        runner.check_refusals().await;
        runner.check_reasoning().await;
        runner.check_overflow().await;
        runner.check_tools().await;
        runner.check_loose_tool().await;
        runner.check_many_tools().await;
        runner.check_model_list().await;
        if chat.images {
            runner.check_image().await;
            runner.check_tool_image().await;
        }
    }

    let search_runner = SearchRunner {
        live: &live,
        client: &client,
    };
    if let Some(embeddings) = &live.embeddings {
        search_runner.check_embeddings(embeddings).await;
    }
    if let Some(rerank_profile) = &live.rerank {
        search_runner.check_rerank(rerank_profile).await;
    }
}
