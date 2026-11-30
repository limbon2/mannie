//! TLS certificate inspection, leaf SHA-256 pinning (self-signed and CA-signed
//! where issuer != subject), cert rotation mismatch protection before sending
//! Basic auth credentials, expiry checks, endpoint edits clearing the pin, and
//! HTTP redirect refusal (ADR-0084).

use mannie_plugin_sdk::testing::FakeSecrets;
use serde_json::json;

use super::support::{
    API_TOKEN, FakeJenkinsServer, USERNAME, expired_cert, hosted_plugin,
    register_pinned_https_server, valid_ca_signed_cert, valid_self_signed_cert,
};

#[tokio::test]
async fn untrusted_cert_blocks_credentials_until_inspected_and_pinned() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let cert = valid_self_signed_cert(10);
    let expected_sha = cert.sha256.clone();
    let fake = FakeJenkinsServer::start_https(cert, "").await;

    let added = hosted
        .invoke(
            "add_server",
            json!({
                "name": "UntrustedCI",
                "baseUrl": fake.base_url(),
                "authMode": "api_token",
                "username": USERNAME,
                "apiToken": API_TOKEN,
            }),
        )
        .await
        .expect("add_server");
    let server_id = added["id"].as_str().unwrap();

    // Without OS trust or a pin, test_connection fails closed BEFORE sending Basic auth.
    let err = hosted
        .invoke("test_connection", json!({ "serverId": server_id }))
        .await
        .expect_err("untrusted cert refused");
    assert_eq!(err.code(), "jenkins.certificate_untrusted");
    assert_eq!(
        fake.auth_attempts(),
        0,
        "no credentials sent to untrusted cert"
    );

    // TLS-only inspection sends zero HTTP requests/credentials and parses cert metadata.
    let info = hosted
        .invoke("inspect_certificate", json!({ "serverId": server_id }))
        .await
        .expect("inspect_certificate");
    assert_eq!(info["sha256"], expected_sha);
    assert_eq!(info["validNow"], true);
    assert_eq!(info["osTrusted"], false);
    assert!(info["subject"].as_str().unwrap().contains("jenkins.local"));
    assert_eq!(fake.auth_attempts(), 0);

    // Pinning with a wrong SHA-256 digest fails with pin_mismatch.
    let wrong_pin = hosted
        .invoke(
            "pin_certificate",
            json!({ "serverId": server_id, "sha256": "aa".repeat(32) }),
        )
        .await
        .expect_err("wrong pin fails");
    assert_eq!(wrong_pin.code(), "jenkins.pin_mismatch");

    // Pinning the inspected leaf SHA-256 succeeds and enables API calls.
    let pinned = hosted
        .invoke(
            "pin_certificate",
            json!({ "serverId": server_id, "sha256": expected_sha }),
        )
        .await
        .expect("pin_certificate");
    assert_eq!(pinned["pinnedCertSha256"], expected_sha);

    let test = hosted
        .invoke("test_connection", json!({ "serverId": server_id }))
        .await
        .expect("test_connection after pin");
    assert_eq!(test["jobCount"], 3);
    assert_eq!(fake.auth_attempts(), 1);
}

#[tokio::test]
async fn ca_signed_leaf_certificate_pins_cleanly_when_issuer_differs() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let fake = FakeJenkinsServer::start_https(valid_ca_signed_cert(11), "").await;

    let added = hosted
        .invoke(
            "add_server",
            json!({
                "name": "CorpCA",
                "baseUrl": fake.base_url(),
                "authMode": "api_token",
                "username": USERNAME,
                "apiToken": API_TOKEN,
            }),
        )
        .await
        .expect("add_server");
    let server_id = added["id"].as_str().unwrap();

    let info = hosted
        .invoke("inspect_certificate", json!({ "serverId": server_id }))
        .await
        .expect("inspect_certificate");
    assert_ne!(info["subject"], info["issuer"]);
    assert!(
        info["issuer"]
            .as_str()
            .unwrap()
            .contains("Corporate Internal Root CA")
    );

    hosted
        .invoke(
            "pin_certificate",
            json!({ "serverId": server_id, "sha256": info["sha256"] }),
        )
        .await
        .expect("pin CA-signed leaf");

    let test = hosted
        .invoke("test_connection", json!({ "serverId": server_id }))
        .await
        .expect("connect using pinned CA-signed leaf");
    assert_eq!(test["jobCount"], 3);
}

#[tokio::test]
async fn rotated_certificate_mismatch_blocks_credentials_and_clear_pin_restores_os_trust() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let fake = FakeJenkinsServer::start_https(valid_self_signed_cert(12), "").await;
    let server = register_pinned_https_server(&hosted, "RotateCI", &fake).await;
    let server_id = server["id"].as_str().unwrap();
    let auth_before = fake.auth_attempts();

    let rotated = valid_self_signed_cert(13);
    let new_sha = rotated.sha256.clone();
    fake.rotate_cert(rotated);

    let err = hosted
        .invoke("list_jobs", json!({ "serverId": server_id }))
        .await
        .expect_err("rotated cert rejected");
    assert_eq!(err.code(), "jenkins.certificate_mismatch");
    assert_eq!(
        fake.auth_attempts(),
        auth_before,
        "no Basic auth credentials sent on rotated cert mismatch"
    );

    let info = hosted
        .invoke("inspect_certificate", json!({ "serverId": server_id }))
        .await
        .expect("inspect rotated cert");
    assert_eq!(info["sha256"], new_sha);
    assert_eq!(info["matchesPin"], false);

    let cleared = hosted
        .invoke("clear_certificate_pin", json!({ "serverId": server_id }))
        .await
        .expect("clear_certificate_pin");
    assert!(cleared["pinnedCertSha256"].is_null());

    let untrusted = hosted
        .invoke("test_connection", json!({ "serverId": server_id }))
        .await
        .expect_err("after clearing pin, untrusted cert fails");
    assert_eq!(untrusted.code(), "jenkins.certificate_untrusted");
}

#[tokio::test]
async fn expired_certificate_is_rejected_and_cannot_be_pinned() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let cert = expired_cert(14);
    let sha = cert.sha256.clone();
    let fake = FakeJenkinsServer::start_https(cert, "").await;

    let added = hosted
        .invoke(
            "add_server",
            json!({
                "name": "ExpiredCI",
                "baseUrl": fake.base_url(),
                "authMode": "api_token",
                "username": USERNAME,
                "apiToken": API_TOKEN,
            }),
        )
        .await
        .expect("add_server");
    let server_id = added["id"].as_str().unwrap();

    let info = hosted
        .invoke("inspect_certificate", json!({ "serverId": server_id }))
        .await
        .expect("inspect expired cert");
    assert_eq!(info["validNow"], false);

    let err = hosted
        .invoke(
            "pin_certificate",
            json!({ "serverId": server_id, "sha256": sha }),
        )
        .await
        .expect_err("pinning expired cert fails");
    assert_eq!(err.code(), "jenkins.certificate_expired");
}

#[tokio::test]
async fn changing_port_clears_pin_and_redirects_are_refused() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let fake_a = FakeJenkinsServer::start_https(valid_self_signed_cert(15), "").await;
    let fake_b = FakeJenkinsServer::start_https(valid_self_signed_cert(16), "").await;
    let server = register_pinned_https_server(&hosted, "MovableCI", &fake_a).await;
    let server_id = server["id"].as_str().unwrap();

    // Redirects are refused instead of forwarding Authorization headers off-origin.
    fake_a.state.lock().unwrap().force_redirect = true;
    let redir_err = hosted
        .invoke("list_jobs", json!({ "serverId": server_id }))
        .await
        .expect_err("302 redirect refused");
    assert_eq!(redir_err.code(), "jenkins.redirect_refused");
    fake_a.state.lock().unwrap().force_redirect = false;

    // Editing only note preserves the pinned certificate.
    let kept = hosted
        .invoke(
            "update_server",
            json!({
                "serverId": server_id,
                "name": "MovableCI",
                "baseUrl": fake_a.base_url(),
                "authMode": "api_token",
                "username": USERNAME,
                "note": "Updated note",
            }),
        )
        .await
        .expect("update note");
    assert_eq!(kept["pinnedCertSha256"], fake_a.sha256());

    // Changing port clears the pinned certificate.
    let moved = hosted
        .invoke(
            "update_server",
            json!({
                "serverId": server_id,
                "name": "MovableCI",
                "baseUrl": fake_b.base_url(),
                "authMode": "api_token",
                "username": USERNAME,
                "note": "Moved to server B",
            }),
        )
        .await
        .expect("update port");
    assert!(moved["pinnedCertSha256"].is_null());
}
