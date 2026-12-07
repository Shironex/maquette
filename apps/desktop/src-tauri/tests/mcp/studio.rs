//! A real MCP client plays the agent with the Tripo Studio MCP: it sends an
//! asset to Tripo Studio, a person approves it, then the agent lists,
//! claims, reports each task and delivers a meshopt packed GLB, which lands
//! in the inbox unpacked. A second send is cancelled while its task runs
//! and the agent's next report says so; a third fails. No network: the
//! Studio calls themselves are only named, never made.

use std::sync::Arc;
use std::time::{Duration, Instant};

use maquette_core::concepts::Concepts;
use maquette_core::pipeline::runner::{NullSink, PipelineRunner};
use maquette_core::providers::JobState;
use maquette_core::thumbs::Thumbnails;
use maquette_desktop_lib::mcp::ensure_token;
use maquette_desktop_lib::mcp::host::Host;
use maquette_desktop_lib::mcp::hub::Hub;
use rmcp::ServiceExt as _;
use rmcp::model::ClientConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Value, json};

use super::sends_projects::{fixture, send, studio};
use super::support::{Client, TestHost, call, call_error, raw_call, text};

const HARBOUR: &str = "harbour";
const LIGHTHOUSE: &str = "lighthouse";

/// Sends the lantern of `project` to Tripo Studio and approves it as the
/// person would, then waits for it to wait for an agent.
async fn approved_send(client: &Client, host: &TestHost, hub: &Hub, project: &str) -> Value {
    approved(client, host, hub, project, send(project, "tripo-studio")).await
}

/// [`approved_send`] with the send's own body.
async fn approved(
    client: &Client,
    host: &TestHost,
    hub: &Hub,
    project: &str,
    body: Value,
) -> Value {
    let sent = call(client, "send_to_3d", body).await;
    assert_eq!(sent["status"], json!("waiting for approval"), "{sent}");
    assert_eq!(sent["provider"], json!("tripo-studio"));
    assert!(
        sent["note"]
            .as_str()
            .is_some_and(|n| n.contains("claim_studio_job")),
        "{sent}"
    );
    let approval = sent["approval"]["id"]
        .as_str()
        .expect("approval")
        .to_string();
    let id = sent["id"].as_str().expect("id").to_string();
    assert!(hub.decide(&approval, true));
    let deadline = Instant::now() + Duration::from_secs(20);
    while host.studio.get(project, &id).map(|j| j.state) != Some(JobState::WaitingForAgent) {
        assert!(Instant::now() < deadline, "the approval never landed");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    sent
}

fn report(project: &str, id: &str, claim: &str, status: &str) -> Value {
    json!({
        "project": project,
        "id": id,
        "claim": claim,
        "step": "model",
        "taskId": "3f0c6a52-0000-4000-8000-000000000001",
        "status": status,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_runs_a_tripo_studio_send_from_claim_to_inbox() {
    maquette_core::providers::http::ensure_crypto();
    let dir = tempfile::tempdir().expect("temp dir");
    let session = fixture(dir.path());
    let host = Arc::new(TestHost {
        studio: studio(&session),
        session,
        runner: PipelineRunner::new(Arc::new(NullSink)),
        concepts: Concepts::new(None, 1, |_| {}),
        thumbs: Thumbnails::new(|_| {}),
    });
    let hub = Arc::new(Hub::new(|| {}));
    let token = ensure_token(&host.session).expect("token");
    let server = maquette_desktop_lib::mcp::server::start(
        0,
        token.clone(),
        host.clone() as Arc<dyn Host>,
        Arc::clone(&hub),
    )
    .expect("start");
    let url = format!("http://127.0.0.1:{}/mcp", server.port());
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(url).auth_header(token),
    );
    let client = ClientConfig::default()
        .serve(transport)
        .await
        .expect("initialize");

    // Studio settings only go with a Tripo Studio send, and are checked.
    let mut by_hand = send(HARBOUR, "by-hand");
    by_hand["studioSettings"] = json!({ "quad": true });
    let refused = call_error(&client, "send_to_3d", by_hand).await;
    assert!(refused.contains("tripo-studio"), "{refused}");
    let mut bad = send(HARBOUR, "tripo-studio");
    bad["studioSettings"] = json!({ "model": "Nexus-v1.0-20260214", "quad": true });
    let refused = call_error(&client, "send_to_3d", bad).await;
    assert!(refused.contains("triangles only"), "{refused}");
    let mut unknown = send(HARBOUR, "tripo-studio");
    unknown["studioSettings"] = json!({ "colour": "red" });
    let refused = call_error(&client, "send_to_3d", unknown).await;
    assert!(refused.contains("There is no preset setting"), "{refused}");

    // Nothing to claim before a person approves.
    let empty = call(&client, "list_studio_jobs", json!({})).await;
    assert_eq!(empty["jobs"], json!([]));

    let sent = approved_send(&client, &host, &hub, HARBOUR).await;
    let id = sent["id"].as_str().expect("id").to_string();
    let read = call(
        &client,
        "get_provider_job",
        json!({ "project": HARBOUR, "id": id }),
    )
    .await;
    assert_eq!(read["status"], json!("waiting-for-agent"), "{read}");
    assert_eq!(read["next"][0]["tool"], json!("list_studio_jobs"), "{read}");

    let listed = call(&client, "list_studio_jobs", json!({ "project": HARBOUR })).await;
    let jobs = listed["jobs"].as_array().expect("jobs");
    assert_eq!(jobs.len(), 1, "{listed}");
    assert_eq!(jobs[0]["claimable"], json!(true));
    assert_eq!(jobs[0]["studioSettings"]["model"], json!("v3.1-20260211"));

    let claimed = call(
        &client,
        "claim_studio_job",
        json!({ "project": HARBOUR, "id": id }),
    )
    .await;
    let claim = claimed["claim"].as_str().expect("claim").to_string();
    let plan = &claimed["plan"];
    assert_eq!(
        plan["model"]["tool"],
        json!("tripo_image_to_model"),
        "{plan}"
    );
    // maq-<project>-<job>-<16 hex of the send's own nonce>-model
    let key = plan["model"]["idempotencyKey"]
        .as_str()
        .expect("key")
        .to_string();
    let nonce = key
        .strip_prefix(&format!("maq-{HARBOUR}-{id}-"))
        .and_then(|rest| rest.strip_suffix("-model"))
        .expect("the key names the project, the job and the step");
    assert!(
        nonce.len() == 16 && nonce.chars().all(|c| c.is_ascii_hexdigit()),
        "{key}"
    );
    assert_eq!(plan["model"]["args"]["idempotency_key"], json!(key));
    assert_eq!(plan["model"]["fill"], json!(["image_key"]));
    // The prop preset's face limit is adaptive, which Studio does not have
    // (left out, HD makes a million triangles): the send asks for the
    // workspace's triangles per model.
    assert_eq!(plan["model"]["args"]["face_limit"], json!(60_000), "{plan}");
    assert_eq!(claimed["studioSettings"]["faceLimit"], json!(60_000));
    assert_eq!(plan["views"][0]["contentType"], json!("image/png"));
    assert!(
        plan["views"][0]["path"]
            .as_str()
            .is_some_and(|p| p.ends_with("front.png"))
    );
    assert_eq!(plan["rig"], Value::Null, "a prop");
    assert!(claimed["rules"].as_array().is_some_and(|r| !r.is_empty()));

    // A second agent is turned away while the first works.
    let held = raw_call(
        &client,
        "claim_studio_job",
        json!({ "project": HARBOUR, "id": id }),
    )
    .await;
    assert_eq!(held.is_error, Some(true));
    let body: Value = serde_json::from_str(&text(&held)).expect("body");
    assert_eq!(body["code"], json!("studio-job-held"), "{body}");

    let running = call(
        &client,
        "report_studio_task",
        report(HARBOUR, &id, &claim, "running"),
    )
    .await;
    assert_eq!(running["status"], json!("running"));
    assert_eq!(running["cancelled"], json!(false));
    let mut done = report(HARBOUR, &id, &claim, "success");
    done["modelId"] = json!("7a1b2c3d-0000-4000-8000-000000000002");
    done["credits"] = json!(30);
    call(&client, "report_studio_task", done).await;

    let relative = call_error(
        &client,
        "deliver_studio_model",
        json!({ "project": HARBOUR, "id": id, "claim": claim, "path": "model.glb" }),
    )
    .await;
    assert!(relative.contains("absolute"), "{relative}");
    let glb = dir.path().join("download.glb");
    std::fs::write(&glb, maquette_core::inbox::fixture::meshopt_packed()).expect("glb");
    let delivered = call(
        &client,
        "deliver_studio_model",
        json!({ "project": HARBOUR, "id": id, "claim": claim, "path": glb }),
    )
    .await;
    assert_eq!(delivered["status"], json!("inbox"), "{delivered}");
    assert_eq!(delivered["unpacked"], json!(true));
    assert_eq!(delivered["agent"]["claimed"], json!(false));
    let file = delivered["inboxFile"]
        .as_str()
        .expect("inbox file")
        .to_string();
    let inbox = call(&client, "list_inbox", json!({})).await;
    assert!(inbox.to_string().contains(&file), "{inbox}");
    assert!(glb.is_file(), "the download stays where it was");

    // A cancel reaches the agent on its next report.
    let other = approved_send(&client, &host, &hub, LIGHTHOUSE).await;
    let other_id = other["id"].as_str().expect("id").to_string();
    let claimed = call(
        &client,
        "claim_studio_job",
        json!({ "project": LIGHTHOUSE, "id": other_id }),
    )
    .await;
    let claim = claimed["claim"].as_str().expect("claim").to_string();
    call(
        &client,
        "report_studio_task",
        report(LIGHTHOUSE, &other_id, &claim, "running"),
    )
    .await;
    let stopped = call(
        &client,
        "cancel_provider_jobs",
        json!({ "project": LIGHTHOUSE, "ids": [other_id] }),
    )
    .await;
    assert_eq!(stopped["stopped"], json!(1), "{stopped}");
    let next = call(
        &client,
        "report_studio_task",
        report(LIGHTHOUSE, &other_id, &claim, "running"),
    )
    .await;
    assert_eq!(next["cancelled"], json!(true), "{next}");
    assert_eq!(
        next["cancelTasks"],
        json!(["3f0c6a52-0000-4000-8000-000000000001"])
    );

    // And a failure ends the send with the agent's reason.
    let third = approved_send(&client, &host, &hub, LIGHTHOUSE).await;
    let third_id = third["id"].as_str().expect("id").to_string();
    let claimed = call(
        &client,
        "claim_studio_job",
        json!({ "project": LIGHTHOUSE, "id": third_id }),
    )
    .await;
    let failed = call(
        &client,
        "fail_studio_job",
        json!({
            "project": LIGHTHOUSE,
            "id": third_id,
            "claim": claimed["claim"],
            "reason": "the upload grant was refused",
        }),
    )
    .await;
    assert_eq!(failed["status"], json!("failed"), "{failed}");
    assert_eq!(
        failed["message"],
        json!("Tripo Studio: the upload grant was refused")
    );
    assert_eq!(failed["next"][0]["tool"], json!("retry_provider_jobs"));
    client.cancel().await.expect("close");
    server.stop();
}

/// Reports one successful Studio task of `step`.
async fn succeed(client: &Client, id: &str, claim: &str, step: &str, motion: Option<&str>, n: u8) {
    let mut body = json!({
        "project": HARBOUR,
        "id": id,
        "claim": claim,
        "step": step,
        "taskId": format!("3f0c6a52-0000-4000-8000-0000000002{n:02}"),
        "status": "success",
        "modelId": format!("7a1b2c3d-0000-4000-8000-0000000002{n:02}"),
    });
    if let Some(motion) = motion {
        body["motion"] = json!(motion);
    }
    call(client, "report_studio_task", body).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_character_arrives_with_the_clips_studio_keeps_apart() {
    maquette_core::providers::http::ensure_crypto();
    let dir = tempfile::tempdir().expect("temp dir");
    let session = fixture(dir.path());
    let host = Arc::new(TestHost {
        studio: studio(&session),
        session,
        runner: PipelineRunner::new(Arc::new(NullSink)),
        concepts: Concepts::new(None, 1, |_| {}),
        thumbs: Thumbnails::new(|_| {}),
    });
    let hub = Arc::new(Hub::new(|| {}));
    let token = ensure_token(&host.session).expect("token");
    let server = maquette_desktop_lib::mcp::server::start(
        0,
        token.clone(),
        host.clone() as Arc<dyn Host>,
        Arc::clone(&hub),
    )
    .expect("start");
    let url = format!("http://127.0.0.1:{}/mcp", server.port());
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(url).auth_header(token),
    );
    let client = ClientConfig::default()
        .serve(transport)
        .await
        .expect("initialize");

    let mut body = send(HARBOUR, "tripo-studio");
    body["variant"] = json!("character");
    let sent = approved(&client, &host, &hub, HARBOUR, body).await;
    let id = sent["id"].as_str().expect("id").to_string();
    let claimed = call(
        &client,
        "claim_studio_job",
        json!({ "project": HARBOUR, "id": id }),
    )
    .await;
    let claim = claimed["claim"].as_str().expect("claim").to_string();
    let plan = &claimed["plan"];
    // The character preset keeps its own face limit.
    assert_eq!(plan["model"]["args"]["face_limit"], json!(50_000), "{plan}");
    let retarget = plan["retarget"].as_array().expect("retarget");
    assert_eq!(retarget.len(), 2, "{plan}");
    assert_eq!(retarget[0]["motion"], json!("preset:idle"));
    assert!(
        retarget[0]["clipFrom"]
            .as_str()
            .is_some_and(|c| c.contains("retarget_result.download_url") && c.contains("clips")),
        "{plan}"
    );
    assert!(
        claimed["rules"].as_array().is_some_and(|r| r
            .iter()
            .any(|rule| rule.as_str().is_some_and(|t| t.contains("skeleton only")))),
        "{claimed}"
    );

    succeed(&client, &id, &claim, "model", None, 1).await;
    succeed(&client, &id, &claim, "rig", None, 2).await;
    succeed(&client, &id, &claim, "retarget", Some("preset:idle"), 3).await;
    succeed(&client, &id, &claim, "retarget", Some("preset:walk"), 4).await;

    let downloads = dir.path().join("downloads");
    std::fs::create_dir_all(&downloads).expect("downloads");
    let model = downloads.join("hero.glb");
    std::fs::write(&model, maquette_core::inbox::fixture::character_still()).expect("model");
    let idle = downloads.join("idle.glb");
    std::fs::write(
        &idle,
        maquette_core::inbox::fixture::skeleton_clip("idle", "mixamorig:"),
    )
    .expect("clip");
    let relative = call_error(
        &client,
        "deliver_studio_model",
        json!({
            "project": HARBOUR, "id": id, "claim": claim, "path": model,
            "clips": [{ "path": "idle.glb", "motion": "preset:idle" }],
        }),
    )
    .await;
    assert!(relative.contains("absolute"), "{relative}");
    let unknown = call_error(
        &client,
        "deliver_studio_model",
        json!({
            "project": HARBOUR, "id": id, "claim": claim, "path": model,
            "clips": [{ "path": idle, "motion": "preset:dance" }],
        }),
    )
    .await;
    assert!(unknown.contains("does not retarget"), "{unknown}");

    // The walk clip retargeted but its file is left out.
    let delivered = call(
        &client,
        "deliver_studio_model",
        json!({
            "project": HARBOUR, "id": id, "claim": claim, "path": model,
            "clips": [{ "path": idle, "motion": "preset:idle" }],
        }),
    )
    .await;
    assert_eq!(delivered["status"], json!("inbox"), "{delivered}");
    assert_eq!(
        delivered["clips"],
        json!([
            { "motion": "preset:idle", "name": "idle", "status": "added" },
            { "motion": "preset:walk", "name": "walk", "status": "not-delivered" },
        ]),
        "{delivered}"
    );
    assert!(
        delivered["message"]
            .as_str()
            .is_some_and(|m| m.contains("With the clips idle")
                && m.contains("walk (retargeted but not delivered)")),
        "{delivered}"
    );
    let file = delivered["inboxFile"].as_str().expect("inbox file");
    let checks = call(&client, "get_inbox_checks", json!({ "id": file })).await;
    let row = checks["checks"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["id"] == json!("animations")))
        .cloned()
        .unwrap_or_default();
    assert_eq!(row["title"], json!("1 animation, without walk"), "{checks}");
    assert_eq!(row["status"], json!("warning"), "{checks}");
    client.cancel().await.expect("close");
    server.stop();
}
