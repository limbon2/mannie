//! The part of a streamed call that both adapters share: sending the request,
//! checking the response, reading the body with its timeouts and limits, and
//! parsing server-sent events. Each adapter supplies a [`Translator`] that
//! turns the events of its API into normalized events.

use std::collections::VecDeque;
use std::pin::Pin;

use futures_util::{Stream, StreamExt};
use mannie_types::run::RunFailure;
use mannie_types::secret::Secret;
use reqwest::RequestBuilder;
use reqwest::header::{CONTENT_TYPE, HeaderMap};

use crate::errors::{self, Context, ErrorDetails};
use crate::provider::{EventStream, ProviderError, ProviderEvent};
use crate::quirks::{Quirks, ResponsesShape};
use crate::sse::{SseEvent, SseParser};
use crate::transport::{HttpClient, MAX_ERROR_BODY_BYTES, MAX_RESPONSE_BYTES};

/// How long Mannie waits for the body of an answer that is not an event
/// stream, which it reads only to log what the answer was.
const ANSWER_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether a stream goes on after an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    /// More events follow.
    Continue,
    /// The translator emitted the end of the call; nothing more is read.
    Finished,
}

/// Turns the events of one API into normalized events.
pub(crate) trait Translator: Send + 'static {
    /// Records response metadata once the stream opens (such as `x-request-id`).
    fn on_open(&mut self, _request_id: Option<String>) {}

    /// Handles one event.
    fn event(
        &mut self,
        event: SseEvent,
        out: &mut Vec<ProviderEvent>,
    ) -> Result<Flow, ProviderError>;

    /// The stream ended without the translator finishing it. Either it
    /// finishes the call now, or the stream was cut.
    fn end(&mut self, out: &mut Vec<ProviderEvent>) -> Result<(), ProviderError>;
}

/// What a call needs besides its request.
pub(crate) struct Call {
    /// The request, ready to send.
    pub(crate) request: RequestBuilder,
    /// The model, for error messages.
    pub(crate) model: String,
    /// The server's quirks, for classifying errors.
    pub(crate) quirks: Quirks,
    /// The credential of the call, so that a server that repeats it in an
    /// error message does not put it into the log.
    pub(crate) credential: Option<Secret>,
}

type Body = Pin<Box<dyn Stream<Item = reqwest::Result<bytes::Bytes>> + Send>>;

/// The state of a call between items.
struct Driver<T> {
    client: HttpClient,
    request: Option<RequestBuilder>,
    model: String,
    quirks: Quirks,
    credential: Option<Secret>,
    body: Option<Body>,
    parser: SseParser,
    translator: T,
    queue: VecDeque<Result<ProviderEvent, ProviderError>>,
    received: usize,
    seen_event: bool,
    stopped: bool,
}

/// Streams a call through `translator`.
pub(crate) fn drive<T: Translator>(client: HttpClient, call: Call, translator: T) -> EventStream {
    let driver = Driver {
        client,
        request: Some(call.request),
        model: call.model,
        quirks: call.quirks,
        credential: call.credential,
        body: None,
        parser: SseParser::new(),
        translator,
        queue: VecDeque::new(),
        received: 0,
        seen_event: false,
        stopped: false,
    };
    Box::pin(futures_util::stream::unfold(
        driver,
        |mut driver| async move { driver.next().await.map(|item| (item, driver)) },
    ))
}

impl<T: Translator> Driver<T> {
    async fn next(&mut self) -> Option<Result<ProviderEvent, ProviderError>> {
        loop {
            if let Some(item) = self.queue.pop_front() {
                return Some(item);
            }
            if self.stopped {
                // Dropping the body closes the connection.
                self.body = None;
                return None;
            }
            if let Some(request) = self.request.take() {
                let opened = open(
                    &self.client,
                    &self.model,
                    &self.quirks,
                    self.credential.as_ref(),
                    request,
                )
                .await;
                match opened {
                    Ok(stream) => {
                        self.translator.on_open(stream.request_id);
                        self.body = Some(stream.body);
                    }
                    Err(error) => self.fail(error),
                }
                continue;
            }
            self.read().await;
        }
    }

    fn fail(&mut self, error: ProviderError) {
        self.queue.push_back(Err(error));
        self.stopped = true;
    }

    /// Reads the next chunk of the body and translates the events it
    /// completes.
    async fn read(&mut self) {
        let Some(body) = self.body.as_mut() else {
            self.stopped = true;
            return;
        };
        let wait = if self.seen_event {
            self.client.timeouts().idle
        } else {
            self.client.timeouts().first_event
        };
        let chunk = match tokio::time::timeout(wait, body.next()).await {
            Err(_elapsed) => return self.fail(timed_out()),
            Ok(None) => return self.end(),
            Ok(Some(Err(error))) => {
                tracing::debug!(error = %error, "the provider's stream broke");
                return self.fail(broken_stream());
            }
            Ok(Some(Ok(chunk))) => chunk,
        };
        self.received = self.received.saturating_add(chunk.len());
        if self.received > MAX_RESPONSE_BYTES {
            tracing::warn!(
                bytes = self.received,
                "the provider's answer is longer than Mannie reads"
            );
            return self.fail(ProviderError::Permanent(RunFailure::InvalidResponse));
        }
        let events = match self.parser.push(&chunk) {
            Ok(events) => events,
            Err(error) => {
                tracing::warn!(
                    %error,
                    bytes = self.received,
                    "the provider's stream is not valid"
                );
                return self.fail(ProviderError::Permanent(RunFailure::InvalidResponse));
            }
        };
        let mut out = Vec::new();
        for event in events {
            self.seen_event = true;
            match self.translator.event(event, &mut out) {
                Ok(Flow::Continue) => {}
                Ok(Flow::Finished) => {
                    self.queue.extend(out.drain(..).map(Ok));
                    self.stopped = true;
                    return;
                }
                Err(error) => {
                    self.queue.extend(out.drain(..).map(Ok));
                    return self.fail(error);
                }
            }
        }
        self.queue.extend(out.into_iter().map(Ok));
    }

    /// The body ended before the translator finished the call.
    fn end(&mut self) {
        if self.parser.has_partial_event() {
            return self.fail(broken_stream());
        }
        let mut out = Vec::new();
        let ended = self.translator.end(&mut out);
        self.queue.extend(out.into_iter().map(Ok));
        match ended {
            Ok(()) => self.stopped = true,
            Err(error) => self.fail(error),
        }
    }
}

/// An opened event stream along with safe response metadata for diagnostics.
struct OpenedStream {
    body: Body,
    request_id: Option<String>,
}

/// Sends the request and checks the response before its body is read. It
/// borrows the driver's fields one by one, so that the stream stays `Send`.
async fn open(
    client: &HttpClient,
    model: &str,
    quirks: &Quirks,
    credential: Option<&Secret>,
    request: RequestBuilder,
) -> Result<OpenedStream, ProviderError> {
    let response = tokio::time::timeout(client.timeouts().headers, request.send())
        .await
        .map_err(|_elapsed| timed_out())?
        .map_err(|error| transport_failure(&error))?;
    let status = response.status();
    let request_id = header_request_id(response.headers(), credential);
    if !status.is_success() {
        let headers = response.headers().clone();
        let body = read_error_body(response, client.timeouts().idle).await;
        let details = ErrorDetails::from_body(&body);
        let context = Context {
            model,
            quirks,
            now: client.clock().now(),
        };
        let error = errors::classify_status(status.as_u16(), &headers, &details, context);
        let code = loggable(details.code.as_deref(), credential).map(|value| log_label(&value));
        let kind = loggable(details.kind.as_deref(), credential).map(|value| log_label(&value));
        let param = loggable(details.param.as_deref(), credential).map(|value| log_label(&value));
        tracing::warn!(
            status = status.as_u16(),
            failure = error.failure().code(),
            code = code.as_deref(),
            kind = kind.as_deref(),
            param = param.as_deref(),
            request_id = request_id.as_deref(),
            "the provider refused the call"
        );
        tracing::debug!(
            status = status.as_u16(),
            code = code.as_deref(),
            param = param.as_deref(),
            request_id = request_id.as_deref(),
            message = loggable(details.message.as_deref(), credential).as_deref(),
            "the provider's refusal message"
        );
        return Err(error);
    }
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_ascii_lowercase());
    let is_event_stream = content_type
        .as_deref()
        .is_some_and(|value| value.starts_with("text/event-stream"));
    // The ChatGPT plan's route sends its event streams without a content type
    // (ADR-0062, decision 10), so there an answer without one is read as the
    // stream that the request asked for. An answer that names another type is
    // still refused, and the stream's other checks still apply.
    let is_unlabeled_plan_stream =
        content_type.is_none() && quirks.responses == ResponsesShape::ChatGptPlan;
    if !is_event_stream && !is_unlabeled_plan_stream {
        // The answer may be an error sent with a success status. Its code and
        // type name it; its message may repeat the owner's content, so only
        // the debug log shows that.
        let body = read_error_body(response, ANSWER_WAIT).await;
        let details = ErrorDetails::from_body(&body);
        let shown_type = content_type.as_deref().map(log_label);
        let code = loggable(details.code.as_deref(), credential).map(|value| log_label(&value));
        let kind = loggable(details.kind.as_deref(), credential).map(|value| log_label(&value));
        let param = loggable(details.param.as_deref(), credential).map(|value| log_label(&value));
        tracing::warn!(
            status = status.as_u16(),
            content_type = shown_type.as_deref(),
            bytes = body.len(),
            code = code.as_deref(),
            kind = kind.as_deref(),
            param = param.as_deref(),
            request_id = request_id.as_deref(),
            "the provider answered without an event stream"
        );
        tracing::debug!(
            request_id = request_id.as_deref(),
            message = loggable(details.message.as_deref(), credential).as_deref(),
            "the provider's answer without an event stream"
        );
        return Err(ProviderError::Permanent(RunFailure::InvalidResponse));
    }
    Ok(OpenedStream {
        body: Box::pin(response.bytes_stream()),
        request_id,
    })
}

/// Logs an error received inside an opened event stream. Metadata goes to
/// `warn`, the message goes only to `debug`, and every server-chosen value is
/// scrubbed of the call's credential and capped in length.
pub(crate) fn log_stream_error(
    event: &str,
    details: &ErrorDetails,
    error: &ProviderError,
    request_id: Option<&str>,
    credential: Option<&Secret>,
) {
    let event = log_label(event);
    let code = loggable(details.code.as_deref(), credential).map(|value| log_label(&value));
    let kind = loggable(details.kind.as_deref(), credential).map(|value| log_label(&value));
    let param = loggable(details.param.as_deref(), credential).map(|value| log_label(&value));
    tracing::warn!(
        event = %event,
        failure = error.failure().code(),
        code = code.as_deref(),
        kind = kind.as_deref(),
        param = param.as_deref(),
        request_id,
        "the provider ended the stream with an error"
    );
    tracing::debug!(
        event = %event,
        failure = error.failure().code(),
        code = code.as_deref(),
        kind = kind.as_deref(),
        param = param.as_deref(),
        request_id,
        message = loggable(details.message.as_deref(), credential).as_deref(),
        "the provider's stream error message"
    );
}

/// Reads the provider's request ID header (`x-request-id` or `request-id`),
/// scrubbed of any echoed credential and capped to a loggable length.
fn header_request_id(headers: &HeaderMap, credential: Option<&Secret>) -> Option<String> {
    let raw = headers
        .get("x-request-id")
        .or_else(|| headers.get("request-id"))
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    loggable(Some(raw), credential).map(|value| log_label(&value))
}

/// A name that the server chose, such as a content type or an event's type,
/// cut to a length that a log line can hold.
pub(crate) fn log_label(name: &str) -> String {
    name.chars().take(64).collect()
}

/// A provider's message as the log may show it: without the credential, in
/// case the server repeats it (security architecture, rules for handling
/// secrets).
pub(crate) fn loggable(message: Option<&str>, credential: Option<&Secret>) -> Option<String> {
    let message = message?;
    let secret = credential
        .map(Secret::expose)
        .filter(|secret| !secret.is_empty());
    Some(match secret {
        Some(secret) => message.replace(secret, "[REDACTED]"),
        None => message.to_owned(),
    })
}

/// Reads at most the first 64 KiB of an error body.
pub(crate) async fn read_error_body(
    response: reqwest::Response,
    wait: std::time::Duration,
) -> Vec<u8> {
    let mut body = Vec::new();
    let mut chunks = response.bytes_stream();
    let reading = async {
        while let Some(Ok(chunk)) = chunks.next().await {
            let room = MAX_ERROR_BODY_BYTES.saturating_sub(body.len());
            body.extend_from_slice(&chunk[..chunk.len().min(room)]);
            if body.len() >= MAX_ERROR_BODY_BYTES {
                break;
            }
        }
    };
    if tokio::time::timeout(wait, reading).await.is_err() {
        tracing::debug!("the provider's error body did not arrive in time");
    }
    body
}

pub(crate) fn timed_out() -> ProviderError {
    ProviderError::Transient {
        cause: RunFailure::TimedOut,
        retry_after: None,
    }
}

pub(crate) fn broken_stream() -> ProviderError {
    ProviderError::Transient {
        cause: RunFailure::BrokenStream,
        retry_after: None,
    }
}

/// Classifies a failure of the HTTP stack before a response arrived.
pub(crate) fn transport_failure(error: &reqwest::Error) -> ProviderError {
    if error.is_redirect() {
        return ProviderError::Permanent(RunFailure::RedirectRefused);
    }
    if error.is_timeout() {
        return timed_out();
    }
    if error.is_builder() {
        return ProviderError::Permanent(RunFailure::InvalidResponse);
    }
    tracing::debug!(%error, "the provider could not be reached");
    ProviderError::Transient {
        cause: RunFailure::ConnectionFailed,
        retry_after: None,
    }
}
