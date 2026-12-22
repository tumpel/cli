mod support;

use serde_json::{json, Value};
use std::time::Duration;
use tokio::process::Command;

#[tokio::test]
async fn config_plan_and_apply_agree_on_the_persona_file_digest() {
    let instructions = "# Reviewer\n\nReview the open pull requests.\n";
    let digest = "00886f0192e639abd356ebd866b2353626219cd5d749bc98354394dd318411eb";
    let inline = "IyBSZXZpZXdlcgoKUmV2aWV3IHRoZSBvcGVuIHB1bGwgcmVxdWVzdHMuCg==";
    let config = json!({
        "personas": [{"name": "reviewer", "harness": "ClaudeCode", "secretSetName": "prod",
                       "connectorNames": [], "files": [{"from": "AGENTS.md", "path": "AGENTS.md"}],
                       "tumpelMcp": false}],
        "secretSets": [{"name": "prod", "secrets": []}],
        "harnessPins": [],
        "hosts": [],
    });
    let mut file = config.clone();
    for kept_when_empty in ["triggers", "crews", "arbiters"] {
        file[kept_when_empty] = json!([]);
    }
    let plan = json!({"changes": [{"action": "Create", "resource": "Persona", "name": "reviewer",
                                   "description": "create persona reviewer"}]})
    .to_string();
    let plan = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{plan}",
        plan.len()
    );
    let directory = tempfile::tempdir().unwrap();
    let credentials = directory.path().join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    std::fs::write(directory.path().join("AGENTS.md"), instructions).unwrap();
    std::fs::write(directory.path().join("tumpel.json"), file.to_string()).unwrap();

    let validated = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new(env!("CARGO_BIN_EXE_tumpel"))
            .env_clear()
            .current_dir(directory.path())
            .args(["config", "validate", "tumpel.json"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(
        String::from_utf8(validated.stderr).unwrap(),
        "tumpel.json matches the TenantConfig schema and every persona file it names is readable\n"
    );
    assert_eq!(validated.status.code(), Some(0));

    let (endpoint, served) = support::serve(vec![plan.clone()]).await;
    let planned = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new(env!("CARGO_BIN_EXE_tumpel"))
            .env_clear()
            .env("TUMPEL_ENDPOINT", &endpoint)
            .env("TUMPEL_ENV_FILE", &credentials)
            .current_dir(directory.path())
            .args(["config", "plan", "tumpel.json"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(String::from_utf8(planned.stderr).unwrap(), "");
    assert_eq!(String::from_utf8(planned.stdout).unwrap(), "create persona reviewer\n");
    assert_eq!(planned.status.code(), Some(0));
    let served = served.await.unwrap();
    let (line, body) = served[0].split_once(" HTTP/1.1 ").unwrap();
    assert_eq!(line, "POST /v1/tenant-config/plan");
    assert_eq!(
        serde_json::from_str::<Value>(body).unwrap(),
        json!({"config": config, "expiryValues": [], "files": [
            {"digest": digest, "from": "AGENTS.md", "mediaType": "application/octet-stream", "sizeBytes": 43}
        ], "secretValues": []})
    );

    let personas =
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n[]";
    let (endpoint, served) = support::serve(vec![personas.to_string(), plan]).await;
    let applied = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new(env!("CARGO_BIN_EXE_tumpel"))
            .env_clear()
            .env("TUMPEL_ENDPOINT", &endpoint)
            .env("TUMPEL_ENV_FILE", &credentials)
            .current_dir(directory.path())
            .args(["config", "apply", "tumpel.json"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(String::from_utf8(applied.stderr).unwrap(), "applied 1 changes\n");
    assert_eq!(String::from_utf8(applied.stdout).unwrap(), "create persona reviewer\n");
    assert_eq!(applied.status.code(), Some(0));
    let served = served.await.unwrap();
    assert_eq!(served[0], "GET /v1/personas HTTP/1.1");
    let (line, body) = served[1].split_once(" HTTP/1.1 ").unwrap();
    assert_eq!(line, "POST /v1/tenant-config/apply");
    assert_eq!(
        serde_json::from_str::<Value>(body).unwrap(),
        json!({"config": config, "expiryValues": [], "files": [
            {"content": inline, "from": "AGENTS.md", "mediaType": "application/octet-stream", "source": "Inline"}
        ], "secretValues": []})
    );
}
