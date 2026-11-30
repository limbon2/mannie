//! Integration tests for the Jenkins plugin: SDK conformance, lifecycle,
//! TLS inspection and leaf pinning, HTTP/HTTPS REST client, anonymous CSRF
//! crumb forwarding, nested folder traversal, parameterized builds, live log
//! streaming, policy grants, secret redaction and `@jenkins` mentions (ADR-0084).

#[expect(
    clippy::unwrap_used,
    reason = "integration tests assert invariants directly with unwrap/expect"
)]
mod integration {
    mod plugin;
    mod support;
    mod tls;
    mod tools;
}
