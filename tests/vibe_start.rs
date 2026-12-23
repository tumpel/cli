mod support;

use serde_json::{json, Value};
use std::time::Duration;
use tokio::process::Command;

const TENANT: &str = "00000000-0000-4000-8000-000000000000";
const PERSONA: &str = "00000000-0000-4000-8000-000000000005";
const SESSION: &str = "00000000-0000-4000-8000-000000000009";

fn answer(body: &Value) -> String {
    let body = body.to_string();
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn persona(harness: &str) -> Value {
    json!({
        "personaId": PERSONA, "tenantId": TENANT, "name": "vibe", "harness": harness,
        "secretSetId": TENANT, "secretSetIds": [TENANT], "connectorIds": [], "toolIds": [], "files": [],
        "tumpelMcp": false, "boxRetention": "Auto", "createdAt": 1, "updatedAt": 1
    })
}

fn started_session() -> Value {
    let turn = json!({"state": "Offered", "turnId": SESSION, "sessionId": SESSION, "tenantId": TENANT,
                      "boxId": TENANT, "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1});
    json!({
        "session": {
            "state": "Idle", "sessionId": SESSION, "name": "wise owl", "tenantId": TENANT, "principalId": TENANT,
            "personaId": PERSONA, "boxId": TENANT, "hostId": TENANT, "harness": "MistralAgent", "harnessVersion": "3.2.0",
            "model": "mistral-medium-3.5", "origin": {"kind": "Prompt"}, "tags": ["team:payments"],
            "startedBy": {"kind": "Person", "principalId": TENANT},
            "repository": "https://github.com/example/project", "boxRetention": "Warm", "boxMemoryMib": 4096,
            "lastTurnId": SESSION, "lastTurnAt": "2026-12-07T00:00:00Z", "lastTurnState": "Offered",
            "lastTurn": turn, "createdAt": 1, "updatedAt": 1
        },
        "turn": turn
    })
}

const START: [&str; 14] = [
    "start",
    "--repository",
    "https://github.com/example/project",
    "--model",
    "mistral-medium-3.5",
    "--persona-id",
    PERSONA,
    "--prompt",
    "Review",
    "--box-retention",
    "Warm",
    "--tag",
    "team:payments",
    "--spine-item=https://tracker.example/items/7",
];

#[tokio::test]
async fn vibe_start_refuses_a_persona_that_does_not_run_vibe_before_the_start_request() {
    let (endpoint, served) = support::serve(vec![answer(&persona("Codex"))]).await;
    let directory = tempfile::tempdir().unwrap();
    let credentials = directory.path().join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    let output = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new(env!("CARGO_BIN_EXE_tumpel"))
            .env_clear()
            .env("TUMPEL_ENDPOINT", &endpoint)
            .env("TUMPEL_ENV_FILE", credentials)
            .current_dir(directory.path())
            .arg("vibe")
            .args(START)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("tumpel: persona {PERSONA} runs Codex, not Mistral Vibe; pass a persona that runs MistralAgent, or start it with tumpel session start\n")
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    assert_eq!(served.await.unwrap(), [format!("GET /v1/personas/{PERSONA} HTTP/1.1")]);
}

#[tokio::test]
async fn vibe_start_sends_the_request_of_session_start_for_a_vibe_persona() {
    let directory = tempfile::tempdir().unwrap();
    let credentials = directory.path().join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();

    let (endpoint, served) = support::serve(vec![answer(&started_session())]).await;
    let session_start = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new(env!("CARGO_BIN_EXE_tumpel"))
            .env_clear()
            .env("TUMPEL_ENDPOINT", &endpoint)
            .env("TUMPEL_ENV_FILE", &credentials)
            .current_dir(directory.path())
            .arg("session")
            .args(START)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    let session_start_requests = served.await.unwrap();

    let (endpoint, served) = support::serve(vec![answer(&persona("MistralAgent")), answer(&started_session())]).await;
    let vibe_start = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new(env!("CARGO_BIN_EXE_tumpel"))
            .env_clear()
            .env("TUMPEL_ENDPOINT", &endpoint)
            .env("TUMPEL_ENV_FILE", &credentials)
            .current_dir(directory.path())
            .arg("vibe")
            .args(START)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();

    assert_eq!(
        session_start_requests,
        [
            r#"POST /v1/sessions HTTP/1.1 {"boxRetention":"Warm","model":"mistral-medium-3.5","personaId":"00000000-0000-4000-8000-000000000005","prompt":"Review","repository":"https://github.com/example/project","spineItem":"https://tracker.example/items/7","tags":["team:payments"]}"#
        ]
    );
    assert_eq!(
        served.await.unwrap(),
        [
            vec![format!("GET /v1/personas/{PERSONA} HTTP/1.1")],
            session_start_requests
        ]
        .concat()
    );
    assert_eq!(vibe_start.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(session_start.stderr.clone()).unwrap(),
        format!("wise owl ({SESSION})\n")
    );
    assert_eq!(vibe_start.stderr, session_start.stderr);
    assert_eq!(
        serde_json::from_slice::<Value>(&vibe_start.stdout).unwrap(),
        started_session()
    );
    assert_eq!(vibe_start.stdout, session_start.stdout);
    assert_eq!(session_start.status.code(), Some(0));
}
