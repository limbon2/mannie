//! Manifest, SDK conformance, server CRUD, HTTP loopback/reverse-proxy prefix,
//! anonymous CSRF crumb + session cookie forwarding, `follow_servers` and
//! `follow_build_log` channels, `work()` tracking, `@jenkins` mentions and
//! `ManagementProvider` tests.

use std::collections::BTreeMap;
use std::sync::Arc;

use futures_util::StreamExt as _;
use mannie_jenkins::commands::interface;
use mannie_jenkins::{JENKINS, MODULE, PLUGIN_MANIFEST, WORK_LOG_STREAMS, mannie_plugin};
use mannie_plugin_harness::conformance::conformance;
use mannie_plugin_harness::host::HostOptions;
use mannie_plugin_sdk::contracts::Secret;
use mannie_plugin_sdk::ipc::ChannelMessage;
use mannie_plugin_sdk::manifest::Manifest;
use mannie_plugin_sdk::points::management::{
    ActionResult, ExecuteActionRequest, ManagementProvider, PrepareActionRequest, PreparedAction,
};
use mannie_plugin_sdk::testing::FakeSecrets;
use serde_json::{Value, json};

use super::support::{
    API_TOKEN, CRUMB_VALUE, FakeJenkinsServer, OWNER_PASSWORD_INPUT, PASSWORD_DEFAULT,
    SESSION_COOKIE, USERNAME, hosted_plugin, register_http_server, register_pinned_https_server,
    valid_self_signed_cert,
};

#[test]
fn manifest_declares_jenkins_store_secrets_and_interface() {
    let manifest = Manifest::parse(PLUGIN_MANIFEST).unwrap();

    assert_eq!(manifest.id.as_str(), JENKINS);
    assert!(manifest.declares("store"));
    assert!(manifest.declares("secrets"));
    assert_eq!(manifest.secrets.keyed, ["server"]);
    assert_eq!(MODULE.name, manifest.id.prefix());

    for migration in MODULE.migrations {
        assert!(migration.sql().contains("jenkins_servers"));
        assert!(migration.sql().contains("jenkins_recent_jobs"));
    }

    let declared = interface();
    let exported = mannie_plugin().plugin.interface();
    assert_eq!(declared.command_names(), exported.command_names());
    assert_eq!(
        declared.channel_names(),
        ["follow_servers", "follow_build_log"]
    );
}

#[tokio::test]
async fn sdk_conformance_passes_without_findings() {
    let secrets = FakeSecrets::new();
    let options = HostOptions::new().with_provider(Arc::new(secrets));

    let findings = conformance(mannie_plugin(), options).await;

    assert_eq!(findings, Vec::<String>::new());
}

#[tokio::test]
async fn server_crud_stores_token_in_keyring_enforces_transport_and_unique_names() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let fake = FakeJenkinsServer::start_http("/jenkins", true, false).await;

    // Public plain HTTP is rejected.
    let public_err = hosted
        .invoke(
            "add_server",
            json!({
                "name": "PublicHttp",
                "baseUrl": "http://ci.example.com",
                "authMode": "api_token",
                "username": USERNAME,
                "apiToken": API_TOKEN,
            }),
        )
        .await
        .expect_err("public HTTP rejected");
    assert_eq!(public_err.code(), "jenkins.transport_not_allowed");

    // Embedded userinfo in URL is rejected at IPC input validation.
    let userinfo_err = hosted
        .invoke(
            "add_server",
            json!({
                "name": "UserInfo",
                "baseUrl": "https://user:pass@ci.example.com",
                "authMode": "anonymous",
            }),
        )
        .await
        .expect_err("URL userinfo rejected");
    assert_eq!(userinfo_err.code(), "invalid_input");

    // Loopback HTTP with reverse-proxy prefix `/jenkins` succeeds.
    let added = register_http_server(&hosted, "Main CI", &fake, false).await;
    let server_id = added["id"].as_str().unwrap();
    assert_eq!(added["name"], "Main CI");
    assert_eq!(added["status"], "ready");
    assert_eq!(added["tokenSet"], true);
    assert_eq!(
        secrets
            .stored(&format!("jenkins/server/{server_id}"))
            .unwrap()
            .expose(),
        API_TOKEN
    );
    assert!(!added.to_string().contains(API_TOKEN));

    // Connection test and nested folder listing work under `/jenkins` prefix.
    let tested = hosted
        .invoke("test_connection", json!({ "serverId": server_id }))
        .await
        .expect("test_connection");
    assert_eq!(tested["jenkinsVersion"], "2.492.1");
    assert_eq!(tested["jobCount"], 3);

    let nested = hosted
        .invoke(
            "list_jobs",
            json!({ "serverId": server_id, "folderPath": "team-a/backend" }),
        )
        .await
        .expect("list nested jobs");
    let nested_arr = nested.as_array().unwrap();
    assert_eq!(nested_arr.len(), 1);
    assert_eq!(nested_arr[0]["fullPath"], "team-a/backend/deploy");

    // Case-insensitive duplicate name is rejected.
    let dup_err = hosted
        .invoke(
            "add_server",
            json!({
                "name": "main ci",
                "baseUrl": fake.base_url(),
                "authMode": "anonymous",
            }),
        )
        .await
        .expect_err("duplicate server name fails");
    assert_eq!(dup_err.code(), "jenkins.name_taken");

    // Removing deletes stored API token.
    hosted
        .invoke("remove_server", json!({ "serverId": server_id }))
        .await
        .expect("remove_server");
    assert!(
        secrets
            .stored(&format!("jenkins/server/{server_id}"))
            .is_none()
    );
}

#[tokio::test]
async fn anonymous_server_forwards_csrf_crumb_and_session_cookie_and_owner_can_send_secret_param() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let fake = FakeJenkinsServer::start_http("", false, true).await;
    let server = register_http_server(&hosted, "AnonCI", &fake, true).await;
    let server_id = server["id"].as_str().unwrap();

    // Job detail masks the PasswordParameterDefinition default value!
    let job = hosted
        .invoke(
            "get_job",
            json!({ "serverId": server_id, "jobPath": "team-a/backend/deploy" }),
        )
        .await
        .expect("get_job");
    assert!(!job.to_string().contains(PASSWORD_DEFAULT));
    let params = job["parameters"].as_array().unwrap();
    let pass_param = params
        .iter()
        .find(|p| p["name"] == "VAULT_UNLOCK")
        .expect("password parameter present");
    assert_eq!(pass_param["kind"], "password");
    assert_eq!(pass_param["hasDefault"], true);
    assert!(pass_param["defaultValue"].is_null());

    // Owner triggers build with regular + secret parameters; CSRF crumb & session cookie are sent.
    let triggered = hosted
        .invoke(
            "trigger_build",
            json!({
                "serverId": server_id,
                "jobPath": "team-a/backend/deploy",
                "parameters": { "ENV": "production", "DRY_RUN": "false" },
                "secretParameters": { "VAULT_UNLOCK": OWNER_PASSWORD_INPUT },
            }),
        )
        .await
        .expect("owner trigger_build");
    assert!(triggered["queueId"].as_u64().is_some());
    assert!(triggered["buildNumber"].as_u64().is_some());
    let triggered_json = triggered.to_string();
    assert!(!triggered_json.contains(OWNER_PASSWORD_INPUT));
    assert!(!triggered_json.contains(CRUMB_VALUE));
    assert!(!triggered_json.contains(SESSION_COOKIE));

    {
        let st = fake.state.lock().unwrap();
        assert!(st.crumb_requests >= 1);
        assert_eq!(st.trigger_requests.len(), 1);
        assert_eq!(st.trigger_requests[0].0, "team-a/backend/deploy");
        assert_eq!(
            st.trigger_requests[0]
                .1
                .get("VAULT_UNLOCK")
                .map(String::as_str),
            Some(OWNER_PASSWORD_INPUT)
        );
    }
}

#[tokio::test]
async fn follow_servers_and_follow_build_log_stream_updates_and_report_work() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let fake = FakeJenkinsServer::start_http("", true, false).await;

    let mut srv_stream = hosted
        .open_channel("follow_servers", Value::Null)
        .await
        .expect("follow_servers");

    let first = srv_stream.next().await.unwrap();
    match first {
        ChannelMessage::Item { item } => assert_eq!(item["servers"].as_array().unwrap().len(), 0),
        other @ ChannelMessage::Ended { .. } => panic!("expected server snapshot, got {other:?}"),
    }

    let server = register_http_server(&hosted, "StreamCI", &fake, false).await;
    let server_id = server["id"].as_str().unwrap();

    let updated = srv_stream.next().await.unwrap();
    match updated {
        ChannelMessage::Item { item } => {
            let list = item["servers"].as_array().unwrap();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0]["name"], "StreamCI");
        }
        other @ ChannelMessage::Ended { .. } => panic!("expected updated servers, got {other:?}"),
    }

    // Stream live console output of running build `simple-build #5` until Complete.
    let mut log_stream = hosted
        .open_channel(
            "follow_build_log",
            json!({
                "serverId": server_id,
                "jobPath": "simple-build",
                "buildNumber": 5,
            }),
        )
        .await
        .expect("follow_build_log");

    let work_during = hosted.host.work(JENKINS).await.expect("work");
    assert!(
        work_during.items.is_empty()
            || (work_during.items.len() == 1 && work_during.items[0].code == WORK_LOG_STREAMS)
    );

    let mut combined_text = String::new();
    let mut saw_complete = false;

    while let Some(msg) = log_stream.next().await {
        match msg {
            ChannelMessage::Item { item } => {
                if item["kind"] == "chunk" {
                    combined_text.push_str(item["text"].as_str().unwrap_or(""));
                } else if item["kind"] == "complete" {
                    assert_eq!(item["status"], "success");
                    saw_complete = true;
                    break;
                }
            }
            ChannelMessage::Ended { .. } => break,
        }
    }

    assert!(saw_complete, "stream delivered Complete event");
    assert!(combined_text.contains("Running simple-build #5"));
    assert!(combined_text.contains("Finished: SUCCESS"));
    drop(log_stream);

    // Wait briefly for stream task cleanup and verify work() returns empty.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let work_after = hosted.host.work(JENKINS).await.expect("work after");
    assert_eq!(work_after.items, []);
}

#[tokio::test]
async fn mentions_suggest_and_resolve_servers_recent_jobs_and_builds() {
    use mannie_plugin_harness::runtime::reply;
    use mannie_plugin_harness::types::{
        MentionPlace, MentionRef, StartConversation, SuggestMentions,
    };

    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let fake = FakeJenkinsServer::start_http("", true, false).await;
    let server = register_http_server(&hosted, "MentionCI", &fake, false).await;
    let server_id = server["id"].as_str().unwrap();

    // Populate recent jobs cache by listing nested folder.
    hosted
        .invoke(
            "list_jobs",
            json!({ "serverId": server_id, "folderPath": "team-a/backend" }),
        )
        .await
        .expect("list_jobs");

    let suggestions = hosted
        .core
        .runtime
        .suggest_mentions(
            SuggestMentions::new(MentionPlace::NewConversation { project_id: None }, "deploy")
                .with_provider(JENKINS),
        )
        .await
        .expect("suggest_mentions");
    assert_eq!(suggestions.groups.len(), 1);
    assert_eq!(suggestions.groups[0].entries.len(), 1);
    assert_eq!(
        suggestions.groups[0].entries[0].key,
        format!("job:{server_id}:team-a/backend/deploy")
    );

    // Resolving server, job and build mentions through a real conversation succeeds without leaking token.
    hosted
        .core
        .model
        .push_reply(reply("Understood Jenkins mentions."));
    let started = hosted
        .core
        .runtime
        .start_conversation(
            StartConversation::new("Check these Jenkins targets").with_mentions(vec![
                MentionRef {
                    provider: JENKINS.to_owned(),
                    key: format!("server:{server_id}"),
                },
                MentionRef {
                    provider: JENKINS.to_owned(),
                    key: format!("job:{server_id}:team-a/backend/deploy"),
                },
                MentionRef {
                    provider: JENKINS.to_owned(),
                    key: format!("build:{server_id}:team-a/backend/deploy#12"),
                },
            ]),
        )
        .await
        .expect("start_conversation with valid mentions");
    let transcript = hosted
        .core
        .wait_for_run(&started.conversation_id, &started.run_id)
        .await;
    let rendered = format!("{transcript:?}");
    assert!(!rendered.contains(API_TOKEN));

    // Invalid traversal job mention is refused before starting a conversation.
    let bad = hosted
        .core
        .runtime
        .start_conversation(
            StartConversation::new("Bad mention").with_mentions(vec![MentionRef {
                provider: JENKINS.to_owned(),
                key: format!("job:{server_id}:../script"),
            }]),
        )
        .await
        .unwrap_err();
    assert!(
        format!("{bad:?}").contains("invalid_target"),
        "expected invalid_target refusal, got {bad:?}"
    );
}

async fn run_jenkins_action(
    provider: &dyn ManagementProvider,
    action: &str,
    arguments: Value,
    secrets: BTreeMap<String, Secret>,
) -> (PreparedAction, ActionResult) {
    let provided_secrets = secrets.keys().cloned().collect();
    let prepared = provider
        .prepare_action(PrepareActionRequest {
            action: action.to_owned(),
            arguments,
            provided_secrets,
        })
        .await
        .expect("prepare_action succeeded");
    let result = provider
        .execute_action(ExecuteActionRequest {
            action: action.to_owned(),
            arguments: prepared.canonical_arguments.clone(),
            secrets,
        })
        .await
        .expect("execute_action succeeded");
    (prepared, result)
}

#[tokio::test]
async fn management_provider_adds_pins_tests_and_removes_server_without_leaking_token() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let fake = FakeJenkinsServer::start_https(valid_self_signed_cert(50), "").await;
    let provider = hosted
        .runtime()
        .management_provider(JENKINS)
        .expect("Jenkins registers a management provider");

    assert_eq!(provider.guide().actions.len(), 7);

    let mut add_secrets = BTreeMap::new();
    add_secrets.insert("apiToken".to_owned(), Secret::new(API_TOKEN.to_owned()));
    let (prepared_add, add_result) = run_jenkins_action(
        provider.as_ref(),
        "add_server",
        json!({
            "name": "ManagedCI",
            "baseUrl": fake.base_url(),
            "authMode": "api_token",
            "username": USERNAME,
            "note": "Managed from chat",
        }),
        add_secrets,
    )
    .await;
    assert!(prepared_add.security_sensitive);
    assert_eq!(prepared_add.secret_fields.len(), 1);
    assert_eq!(prepared_add.secret_fields[0].key, "apiToken");
    assert!(
        !serde_json::to_string(&add_result)
            .unwrap()
            .contains(API_TOKEN)
    );
    let server_id = add_result.data.as_ref().unwrap()["serverId"]
        .as_str()
        .unwrap()
        .to_owned();

    let (_, cert_res) = run_jenkins_action(
        provider.as_ref(),
        "inspect_certificate",
        json!({ "serverId": server_id }),
        BTreeMap::new(),
    )
    .await;
    let sha256 = cert_res.data.as_ref().unwrap()["sha256"]
        .as_str()
        .unwrap()
        .to_owned();

    run_jenkins_action(
        provider.as_ref(),
        "pin_certificate",
        json!({ "serverId": server_id, "sha256": sha256 }),
        BTreeMap::new(),
    )
    .await;

    let (_, test_res) = run_jenkins_action(
        provider.as_ref(),
        "test_connection",
        json!({ "serverId": server_id }),
        BTreeMap::new(),
    )
    .await;
    assert_eq!(test_res.data.as_ref().unwrap()["jobCount"], 3);

    let snapshot = provider.inspect(None).await.expect("inspect succeeds");
    assert!(
        !serde_json::to_string(&snapshot)
            .unwrap()
            .contains(API_TOKEN)
    );
    assert_eq!(snapshot.data["readyCount"], 1);

    run_jenkins_action(
        provider.as_ref(),
        "remove_server",
        json!({ "serverId": server_id }),
        BTreeMap::new(),
    )
    .await;
    assert!(
        secrets
            .stored(&format!("jenkins/server/{server_id}"))
            .is_none()
    );
}

#[tokio::test]
async fn pinned_https_server_works_with_reverse_proxy_prefix() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let fake = FakeJenkinsServer::start_https(valid_self_signed_cert(51), "/ci").await;
    let server = register_pinned_https_server(&hosted, "PrefixHttps", &fake).await;
    let server_id = server["id"].as_str().unwrap();

    let jobs = hosted
        .invoke("list_jobs", json!({ "serverId": server_id }))
        .await
        .expect("list_jobs over prefixed HTTPS");
    assert_eq!(jobs.as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn get_job_discovers_dynamic_active_choice_extended_and_git_parameter_options() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, false).await;
    let fake = FakeJenkinsServer::start_http("/jenkins", false, true).await;
    let server = register_http_server(&hosted, "DynamicCI", &fake, true).await;
    let server_id = server["id"].as_str().unwrap();

    let job = hosted
        .invoke(
            "get_job",
            json!({ "serverId": server_id, "jobPath": "dynamic-deploy" }),
        )
        .await
        .expect("get_job dynamic-deploy");

    assert!(!job.to_string().contains(PASSWORD_DEFAULT));

    let params = job["parameters"].as_array().unwrap();
    let names: Vec<&str> = params.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["REGION", "STRATEGY", "BRANCH", "DEPLOY_TOKEN"]);

    assert_eq!(params[0]["kind"], "choice");
    assert_eq!(
        params[0]["choices"],
        json!(["us-east-1", "eu-west-1", "ap-south-1"])
    );
    assert_eq!(params[0]["defaultValue"], "us-east-1");

    assert_eq!(params[1]["kind"], "choice");
    assert_eq!(
        params[1]["choices"],
        json!(["rolling", "blue-green", "canary"])
    );
    assert_eq!(params[1]["defaultValue"], "rolling");

    assert_eq!(params[2]["kind"], "choice");
    assert_eq!(
        params[2]["choices"],
        json!(["origin/main", "origin/release-2"])
    );
    assert_eq!(params[2]["defaultValue"], "origin/main");

    assert_eq!(params[3]["kind"], "password");
    assert_eq!(params[3]["choices"], json!([]));
    assert!(params[3]["defaultValue"].is_null());
}
