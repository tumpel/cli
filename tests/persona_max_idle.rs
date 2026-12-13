mod support;

use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

const ID: &str = "00000000-0000-4000-8000-000000000001";

fn persona(max_idle_seconds: Option<i32>) -> Value {
    let mut persona = json!({"personaId": ID, "tenantId": ID, "name": "foreman", "harness": "Codex",
                             "secretSetId": ID, "secretSetIds": [ID], "toolIds": [],
                             "boxRetention": "Warm", "connectorIds": [], "files": [], "tumpelMcp": false,
                             "createdAt": 1, "updatedAt": 1});
    if let Some(seconds) = max_idle_seconds {
        persona["maxIdleSeconds"] = json!(seconds);
    }
    persona
}

async fn run(directory: &Path, args: &[&str], answers: &[Value]) -> (String, Vec<String>) {
    let responses = answers
        .iter()
        .map(|body| {
            let body = body.to_string();
            format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
        })
        .collect();
    let (endpoint, served) = support::serve(responses).await;
    let credentials = directory.join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    let output = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new(env!("CARGO_BIN_EXE_tumpel"))
            .env_clear()
            .env("TUMPEL_ENDPOINT", &endpoint)
            .env("TUMPEL_ENV_FILE", credentials)
            .current_dir(directory)
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (String::from_utf8(output.stdout).unwrap(), served.await.unwrap())
}

fn sent(line: &str) -> Value {
    serde_json::from_str(line.split_once(" HTTP/1.1 ").unwrap().1).unwrap()
}

#[tokio::test]
async fn persona_create_sends_max_idle_seconds_only_when_the_flag_is_given() {
    let directory = tempfile::tempdir().unwrap();
    let create = [
        "persona",
        "create",
        "--name",
        "foreman",
        "--harness",
        "Codex",
        "--secret-set-id",
        ID,
        "--no-connectors",
    ];

    let (stdout, served) = run(directory.path(), &create, &[persona(None)]).await;
    assert_eq!(sent(&served[0]).get("maxIdleSeconds"), None);
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), persona(None));

    let (stdout, served) = run(
        directory.path(),
        &[&create[..], &["--max-idle-seconds", "0"]].concat(),
        &[persona(Some(0))],
    )
    .await;
    assert_eq!(sent(&served[0])["maxIdleSeconds"], json!(0));
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), persona(Some(0)));
}

#[tokio::test]
async fn persona_update_sends_max_idle_seconds_only_when_the_flag_is_given() {
    let directory = tempfile::tempdir().unwrap();

    let (_, served) = run(
        directory.path(),
        &["persona", "update", ID, "--name", "foreman"],
        &[persona(Some(600)), persona(Some(600))],
    )
    .await;
    assert_eq!(sent(&served[1]).get("maxIdleSeconds"), None);

    let (_, served) = run(
        directory.path(),
        &["persona", "update", ID, "--max-idle-seconds", "0"],
        &[persona(Some(600)), persona(Some(0))],
    )
    .await;
    assert_eq!(sent(&served[1])["maxIdleSeconds"], json!(0));
}

#[tokio::test]
async fn persona_patch_sends_max_idle_seconds_only_when_the_flag_is_given() {
    let directory = tempfile::tempdir().unwrap();

    let (_, served) = run(
        directory.path(),
        &["persona", "patch", ID, "--name", "foreman"],
        &[persona(Some(600))],
    )
    .await;
    assert_eq!(sent(&served[0]).get("maxIdleSeconds"), None);

    let (_, served) = run(
        directory.path(),
        &["persona", "patch", ID, "--max-idle-seconds", "0"],
        &[persona(Some(0))],
    )
    .await;
    assert_eq!(sent(&served[0])["maxIdleSeconds"], json!(0));
}

#[tokio::test]
async fn config_init_writes_max_idle_seconds_only_above_zero() {
    let directory = tempfile::tempdir().unwrap();
    let personas: Vec<Value> = [("none", None), ("zero", Some(0)), ("limited", Some(600))]
        .into_iter()
        .map(|(name, seconds)| {
            let mut persona = persona(seconds);
            persona["name"] = json!(name);
            persona
        })
        .collect();
    let secret_sets =
        json!([{"secretSetId": ID, "tenantId": ID, "name": "github", "keys": [], "createdAt": 1, "updatedAt": 1}]);

    let (_, served) = run(
        directory.path(),
        &["config", "init", "tumpel.json"],
        &[json!(personas), secret_sets, json!([]), json!([]), json!([]), json!([])],
    )
    .await;
    assert_eq!(
        served,
        [
            "GET /v1/personas HTTP/1.1",
            "GET /v1/secret-sets HTTP/1.1",
            "GET /v1/harnesses/pins HTTP/1.1",
            "GET /v1/hosts HTTP/1.1",
            "GET /v1/connectors HTTP/1.1",
            "GET /v1/triggers HTTP/1.1"
        ]
    );
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(directory.path().join("tumpel.json")).unwrap()).unwrap();
    let limits: Vec<Option<&Value>> = written["personas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|persona| persona.get("maxIdleSeconds"))
        .collect();
    assert_eq!(limits, [None, None, Some(&json!(600))]);
}
