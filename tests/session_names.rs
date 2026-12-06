mod support;

use serde_json::{json, Value};
use std::time::Duration;
use tokio::process::Command;

const ID: &str = "00000000-0000-4000-8000-000000000001";
const SESSION: &str = "00000000-0000-4000-8000-000000000002";

fn ok(body: &Value) -> String {
    let body = body.to_string();
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn session() -> Value {
    json!({
        "state": "Idle", "sessionId": SESSION, "name": "wise owl", "tenantId": ID, "principalId": ID,
        "personaId": ID, "boxId": ID, "hostId": ID, "harness": "Codex", "harnessVersion": "1.0",
        "model": "test-model", "origin": {"kind": "Prompt"}, "tags": [],
        "startedBy": {"kind": "Person", "principalId": ID},
        "repository": "https://github.com/example/project", "boxRetention": "Warm",
        "lastTurnId": ID, "lastTurnAt": "2026-11-24T00:00:00Z", "lastTurnState": "Offered",
        "lastTurn": {"state": "Offered", "turnId": ID, "sessionId": SESSION, "tenantId": ID,
                     "boxId": ID, "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1},
        "createdAt": 1, "updatedAt": 1
    })
}

#[tokio::test]
async fn session_get_reads_a_session_by_name_and_shows_the_name_beside_its_session_id() {
    let (endpoint, served) = support::serve(vec![ok(&session())]).await;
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
            .args(["session", "get", "Wise Owl"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("wise owl ({SESSION})\n")
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(served.await.unwrap(), ["GET /v1/sessions/Wise%20Owl HTTP/1.1"]);
    assert_eq!(serde_json::from_slice::<Value>(&output.stdout).unwrap(), session());
}

#[tokio::test]
async fn trigger_create_sends_the_session_id_a_name_resolves_to() {
    let trigger = json!({"triggerId": ID, "tenantId": ID, "principalId": ID, "name": "wake-status",
                         "personaId": ID, "model": "test-model", "prompt": "Read", "sessionId": SESSION,
                         "source": {"kind": "GitHub", "event": "status", "conditions": []},
                         "createdAt": 1, "updatedAt": 1});
    let (endpoint, served) = support::serve(vec![ok(&session()), ok(&trigger)]).await;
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
            .args([
                "trigger",
                "create",
                "--name",
                "wake-status",
                "--source",
                "GitHub",
                "--event",
                "status",
                "--persona-id",
                ID,
                "--model",
                "test-model",
                "--prompt",
                "Read",
                "--session-id",
                "wise owl",
            ])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        served.await.unwrap(),
        [
            "GET /v1/sessions/wise%20owl HTTP/1.1".to_string(),
            format!(
                r#"POST /v1/triggers HTTP/1.1 {{"model":"test-model","name":"wake-status","personaId":"{ID}","prompt":"Read","sessionId":"{SESSION}","source":{{"conditions":[],"event":"status","kind":"GitHub"}}}}"#
            ),
        ]
    );
    assert_eq!(serde_json::from_slice::<Value>(&output.stdout).unwrap(), trigger);
}
