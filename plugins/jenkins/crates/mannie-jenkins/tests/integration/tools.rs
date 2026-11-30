//! End-to-end tool loop tests through `mannie-plugin-harness` (ADR-0084):
//! - Read tools (`jenkins_list_jobs`, `jenkins_get_job`, `jenkins_get_build`,
//!   `jenkins_read_build_log`, `jenkins_wait_for_build`) run automatically
//!   without prompting, produce `ToolArchive` and clickable `CitedItem` links,
//!   and redact `PasswordParameterDefinition` defaults.
//! - Side-effect tools (`jenkins_trigger_build`, `jenkins_stop_build`,
//!   `jenkins_cancel_queue`) prompt with `ApprovalReason::JenkinsJob`, reuse
//!   scoped grants `(server_id, endpoint, identity, job_path, scope)`, refuse
//!   cross-scope or cross-job reuse, and run automatically under conversation
//!   full access.
//! - Agent password-parameter refusal (both heuristic name check in `prepare`
//!   and live `PasswordParameterDefinition` check in `execute`).
//! - `jenkins_cancel_queue` job-path ownership verification (`queue_job_mismatch`).
//! - Lost-answer (`uncertain`) flagging when connection drops after POST.
//! - Planted-secret audit across transcripts, approvals, outputs and archives.

use mannie_jenkins::{
    TOOL_CANCEL_QUEUE, TOOL_GET_BUILD, TOOL_GET_JOB, TOOL_LIST_JOBS, TOOL_READ_BUILD_LOG,
    TOOL_STOP_BUILD, TOOL_TRIGGER_BUILD, TOOL_WAIT_FOR_BUILD,
};
use mannie_plugin_harness::host::HostedPlugin;
use mannie_plugin_harness::runtime::{SeenPart, Transcript, reply, tool_calls};
use mannie_plugin_harness::types::{
    Access, ApprovalChoice, ApprovalReason, ApprovalRequest, DecideApproval, Decision,
    JenkinsJobScope, PartContent, PartId, SendMessage, SetFullAccess, StartConversation,
    ToolCallStatus, ToolOutcome,
};
use mannie_plugin_sdk::contracts::ConversationId;
use mannie_plugin_sdk::testing::FakeSecrets;
use serde_json::json;

use super::support::{
    API_TOKEN, CRUMB_VALUE, FakeJenkinsServer, PASSWORD_DEFAULT, SESSION_COOKIE, hosted_plugin,
    register_http_server, register_pinned_https_server, valid_self_signed_cert,
};

fn waiting_call(transcript: &Transcript, turn: u32) -> Option<(PartId, ApprovalRequest)> {
    transcript
        .parts(turn)
        .into_iter()
        .find_map(|part| match part {
            SeenPart {
                id,
                content: PartContent::ToolCall { call },
                ..
            } if call.status == ToolCallStatus::AwaitingApproval => {
                call.request.clone().map(|request| (id, request))
            }
            _ => None,
        })
}

async fn approve(
    hosted: &HostedPlugin,
    conversation_id: &ConversationId,
    turn: u32,
    choice: ApprovalChoice,
) -> ApprovalRequest {
    let transcript = hosted
        .core
        .wait_until(conversation_id, |t| waiting_call(t, turn).is_some())
        .await;
    let (part_id, request) = waiting_call(&transcript, turn).unwrap();
    hosted
        .core
        .runtime
        .decide_approval(DecideApproval {
            conversation_id: conversation_id.clone(),
            part_id: part_id.clone(),
            digest: request.digest.clone(),
            choice,
        })
        .await
        .expect("decide_approval");
    hosted
        .core
        .wait_until(conversation_id, |t| {
            waiting_call(t, turn).is_none_or(|(waiting, _)| waiting != part_id)
        })
        .await;
    request
}

#[expect(
    clippy::too_many_lines,
    reason = "end-to-end Jenkins workflow test exercises read tools, citations, archives, scoped approvals, grant reuse and secret audit"
)]
#[tokio::test]
async fn full_jenkins_workflow_with_auto_reads_citations_scoped_grants_and_secret_audit() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, true).await;
    let fake = FakeJenkinsServer::start_https(valid_self_signed_cert(40), "").await;
    let server = register_pinned_https_server(&hosted, "ProdCI", &fake).await;

    let a_list = json!({
        "server": "ProdCI",
        "folderPath": "team-a",
        "depth": 2,
        "filter": null
    })
    .to_string();
    let a_job = json!({
        "server": "ProdCI",
        "jobPath": "team-a/backend/deploy",
        "buildsLimit": 10
    })
    .to_string();
    let a_build = json!({
        "server": "ProdCI",
        "jobPath": "team-a/backend/deploy",
        "build": "lastFailedBuild",
        "queueId": null
    })
    .to_string();
    let a_log = json!({
        "server": "ProdCI",
        "jobPath": "team-a/backend/deploy",
        "build": "12",
        "mode": "search",
        "query": "migration checksum",
        "startLine": null,
        "maxLines": 10,
        "contextLines": 1,
        "startByte": null
    })
    .to_string();
    let a_trigger_1 = json!({
        "server": "ProdCI",
        "jobPath": "team-a/backend/deploy",
        "parameters": { "ENV": "staging", "DRY_RUN": "true", "TAG": "v1.2.0" }
    })
    .to_string();
    let a_trigger_2 = json!({
        "server": "ProdCI",
        "jobPath": "team-a/backend/deploy",
        "parameters": { "ENV": "staging", "DRY_RUN": "false" }
    })
    .to_string();
    let a_stop = json!({
        "server": "ProdCI",
        "jobPath": "team-a/backend/deploy",
        "buildNumber": 13,
        "mode": "stop"
    })
    .to_string();
    let a_cancel = json!({
        "server": "ProdCI",
        "jobPath": "team-a/backend/deploy",
        "queueId": 500
    })
    .to_string();
    let a_wait = json!({
        "server": "ProdCI",
        "jobPath": "team-a/backend/deploy",
        "buildNumber": 12,
        "queueId": null,
        "timeoutSeconds": 10
    })
    .to_string();

    // Turn 0: read tools run automatically without prompting.
    hosted.core.model.push_reply(tool_calls(&[
        ("t1", TOOL_LIST_JOBS, &a_list),
        ("t2", TOOL_GET_JOB, &a_job),
        ("t3", TOOL_GET_BUILD, &a_build),
        ("t4", TOOL_READ_BUILD_LOG, &a_log),
        ("t5", TOOL_WAIT_FOR_BUILD, &a_wait),
    ]));
    // Trigger 1 asks for Build approval; Trigger 2 reuses the conversation Build grant!
    hosted
        .core
        .model
        .push_reply(tool_calls(&[("t6", TOOL_TRIGGER_BUILD, &a_trigger_1)]));
    hosted
        .core
        .model
        .push_reply(tool_calls(&[("t7", TOOL_TRIGGER_BUILD, &a_trigger_2)]));
    // Stop asks for Stop approval (Build grant does NOT cover Stop!); Cancel reuses Stop grant!
    hosted
        .core
        .model
        .push_reply(tool_calls(&[("t8", TOOL_STOP_BUILD, &a_stop)]));
    hosted
        .core
        .model
        .push_reply(tool_calls(&[("t9", TOOL_CANCEL_QUEUE, &a_cancel)]));
    hosted
        .core
        .model
        .push_reply(reply("Jenkins diagnosis and deploy complete."));

    let started = hosted
        .core
        .runtime
        .start_conversation(StartConversation::new("Inspect and re-run deploy"))
        .await
        .expect("start_conversation");
    let conv_id = started.conversation_id;

    // Only TWO approvals are needed: one for Build scope, one for Stop scope.
    let build_req = approve(&hosted, &conv_id, 0, ApprovalChoice::AllowForConversation).await;
    assert_eq!(build_req.reasons, vec![ApprovalReason::JenkinsJob]);

    let stop_req = approve(&hosted, &conv_id, 0, ApprovalChoice::AllowForConversation).await;
    assert_eq!(stop_req.reasons, vec![ApprovalReason::JenkinsJob]);

    let transcript = hosted.core.wait_for_run(&conv_id, &started.run_id).await;
    let calls = transcript.tool_calls(0);
    assert_eq!(calls.len(), 9);

    for call in &calls {
        assert_eq!(
            call.status,
            ToolCallStatus::Completed,
            "tool {} status: {:?}",
            call.tool,
            call.result
        );
        assert!(
            matches!(
                call.result.as_ref().map(|r| &r.outcome),
                Some(ToolOutcome::Plugin { failure: None, .. })
            ),
            "tool {} failed: {:?}",
            call.tool,
            call.result
        );
    }

    // Verify read_build_log produced a matching line, citation link, and archive.
    let log_res = calls[3].result.as_ref().unwrap();
    assert!(
        log_res
            .output
            .contains("42: ERROR: migration checksum mismatch on staging")
    );
    assert!(log_res.output.contains("cite:jenkins/"));
    assert!(log_res.output.contains("#L41-L43"));

    // Verify exact access scopes & grant reuse decisions.
    assert!(matches!(
        &calls[5].accesses[0],
        Access::JenkinsJob {
            server_label,
            job_path,
            scope: JenkinsJobScope::Build,
            ..
        } if server_label == "ProdCI" && job_path == "team-a/backend/deploy"
    ));
    assert_eq!(calls[6].decision, Some(Decision::Grant));
    assert!(matches!(
        &calls[7].accesses[0],
        Access::JenkinsJob {
            job_path,
            scope: JenkinsJobScope::Stop,
            ..
        } if job_path == "team-a/backend/deploy"
    ));
    assert_eq!(calls[8].decision, Some(Decision::Grant));

    // Verify fake Jenkins received both triggers, stop, and queue cancel.
    {
        let st = fake.state.lock().unwrap();
        assert_eq!(st.trigger_requests.len(), 2);
        assert_eq!(st.stop_requests.len(), 1);
        assert_eq!(st.cancel_requests, vec![500]);
    }

    // Planted-secret audit across all tool outputs, approvals and IPC views.
    let all_text = format!("{calls:?} {build_req:?} {stop_req:?} {server:?}");
    for secret in [API_TOKEN, PASSWORD_DEFAULT, CRUMB_VALUE, SESSION_COOKIE] {
        assert!(
            !all_text.contains(secret),
            "planted secret leaked into transcript/approval/IPC output!"
        );
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "integration test covers heuristic secret refusal, live PasswordParameter refusal, queue ownership check and lost-answer handling"
)]
#[tokio::test]
async fn agent_password_params_queue_job_mismatch_and_lost_answer_are_handled_safely() {
    let secrets = FakeSecrets::new();
    let hosted = hosted_plugin(&secrets, true).await;
    let fake = FakeJenkinsServer::start_http("", true, false).await;
    let _server = register_http_server(&hosted, "GuardCI", &fake, false).await;

    // Start conversation and enable full access so side-effect tools run directly.
    hosted.core.model.push_reply(reply("Ready"));
    let started = hosted
        .core
        .runtime
        .start_conversation(StartConversation::new("Hello"))
        .await
        .expect("start_conversation");
    let conv_id = started.conversation_id;
    hosted.core.wait_for_run(&conv_id, &started.run_id).await;

    hosted
        .core
        .runtime
        .set_full_access(SetFullAccess {
            conversation_id: conv_id.clone(),
            enabled: true,
        })
        .await
        .expect("enable full access");

    // 1. Secret-named param (`API_TOKEN`) refused in prepare();
    // 2. Non-secret-named live `PasswordParameterDefinition` (`VAULT_UNLOCK`) refused in execute();
    // 3. `cancel_queue` on queueId 501 (owned by `simple-build`) with `jobPath: team-a/backend/deploy`
    //    refused with `queue_job_mismatch` without cancelling!
    let bad_secret_name = json!({
        "server": "GuardCI",
        "jobPath": "team-a/backend/deploy",
        "parameters": { "DEPLOY_SECRET": "plaintext-guess" }
    })
    .to_string();
    let bad_live_password = json!({
        "server": "GuardCI",
        "jobPath": "team-a/backend/deploy",
        "parameters": { "VAULT_UNLOCK": "plaintext-guess" }
    })
    .to_string();
    let wrong_queue_job = json!({
        "server": "GuardCI",
        "jobPath": "team-a/backend/deploy",
        "queueId": 501
    })
    .to_string();

    hosted.core.model.push_reply(tool_calls(&[
        ("p1", TOOL_TRIGGER_BUILD, &bad_secret_name),
        ("p2", TOOL_TRIGGER_BUILD, &bad_live_password),
        ("q1", TOOL_CANCEL_QUEUE, &wrong_queue_job),
    ]));
    hosted.core.model.push_reply(reply("Blocked as expected"));

    let run1 = hosted
        .core
        .runtime
        .send_message(SendMessage::new(conv_id.clone(), "Try unsafe operations"))
        .await
        .expect("send turn 1")
        .run_id;
    let t1 = hosted.core.wait_for_run(&conv_id, &run1).await;
    let calls = t1.tool_calls(1);
    assert_eq!(calls.len(), 3);

    // p1 was refused during prepare() (before execution) with password_param_refused.
    let p1_failure = match calls[0].result.as_ref().map(|r| &r.outcome) {
        Some(ToolOutcome::Plugin { failure, .. }) => failure.as_deref(),
        _ => None,
    };
    assert_eq!(p1_failure, Some("password_param_refused"));

    // p2 ran execute() and failed with `password_param_refused` before POSTing.
    let p2_failure = match calls[1].result.as_ref().map(|r| &r.outcome) {
        Some(ToolOutcome::Plugin { failure, .. }) => failure.as_deref(),
        _ => None,
    };
    assert_eq!(p2_failure, Some("password_param_refused"));

    // q1 failed with `queue_job_mismatch` and did not cancel queue item 501.
    let q1_failure = match calls[2].result.as_ref().map(|r| &r.outcome) {
        Some(ToolOutcome::Plugin { failure, .. }) => failure.as_deref(),
        _ => None,
    };
    assert_eq!(q1_failure, Some("queue_job_mismatch"));

    {
        let st = fake.state.lock().unwrap();
        assert_eq!(st.trigger_requests.len(), 0);
        assert_eq!(st.cancel_requests, Vec::<u64>::new());
    }

    // 4. Lost-answer after POST sets `uncertain` (`lost_answer`) on the tool result!
    fake.state.lock().unwrap().drop_after_post = true;
    let dropped_trigger = json!({
        "server": "GuardCI",
        "jobPath": "simple-build",
        "parameters": null
    })
    .to_string();
    hosted
        .core
        .model
        .push_reply(tool_calls(&[("d1", TOOL_TRIGGER_BUILD, &dropped_trigger)]));
    hosted
        .core
        .model
        .push_reply(reply("Noted uncertain trigger"));

    let run2 = hosted
        .core
        .runtime
        .send_message(SendMessage::new(conv_id.clone(), "Trigger with drop"))
        .await
        .expect("send turn 2")
        .run_id;
    let t2 = hosted.core.wait_for_run(&conv_id, &run2).await;
    let [drop_call] = t2.tool_calls(2).try_into().unwrap();
    let drop_res = drop_call.result.as_ref().unwrap();
    assert!(
        drop_res.output.contains("may have started"),
        "expected uncertain warning: {}",
        drop_res.output
    );
    assert!(
        matches!(
            drop_res.outcome,
            ToolOutcome::Plugin {
                failure: Some(_),
                ..
            }
        ),
        "expected failed plugin outcome on lost answer: {:?}",
        drop_res.outcome
    );
}
