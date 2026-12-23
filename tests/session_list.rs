mod support;

use serde_json::{json, Value};
use std::time::Duration;
use tokio::process::Command;

const TENANT: &str = "00000000-0000-4000-8000-000000000000";

fn session(number: usize) -> Value {
    let id = format!("00000000-0000-4000-8000-{number:012}");
    json!({
        "state": "Idle", "sessionId": id, "tenantId": TENANT, "principalId": TENANT,
        "personaId": TENANT, "boxId": TENANT, "hostId": TENANT, "harness": "Codex", "harnessVersion": "1.0",
        "model": "test-model", "origin": {"kind": "Prompt"}, "tags": [],
        "startedBy": {"kind": "Person", "principalId": TENANT},
        "repository": "https://github.com/example/project", "boxRetention": "Warm", "boxMemoryMib": 4096,
        "lastTurnId": id, "lastTurnAt": "2026-11-24T00:00:00Z", "lastTurnState": "Offered",
        "lastTurn": {"state": "Offered", "turnId": id, "sessionId": id, "tenantId": TENANT,
                     "boxId": TENANT, "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1},
        "createdAt": number, "updatedAt": number
    })
}

#[tokio::test]
async fn session_list_pages_through_every_session_fifty_at_a_time() {
    let sessions: Vec<Value> = (1..=120).map(session).collect();
    let answers = sessions
        .chunks(50)
        .map(|page| {
            let body = Value::from(page).to_string();
            format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
        })
        .collect();
    let (endpoint, served) = support::serve(answers).await;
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
            .args(["session", "list"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        (1..=120)
            .map(|number| format!("00000000-0000-4000-8000-{number:012}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        served.await.unwrap(),
        [
            "GET /v1/sessions?limit=50 HTTP/1.1",
            "GET /v1/sessions?after=50%3A00000000-0000-4000-8000-000000000050&limit=50 HTTP/1.1",
            "GET /v1/sessions?after=100%3A00000000-0000-4000-8000-000000000100&limit=50 HTTP/1.1",
        ]
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        Value::from(sessions)
    );
}

#[tokio::test]
async fn session_archive_by_state_reads_an_exact_multiple_of_fifty_until_an_empty_page() {
    let sessions: Vec<Value> = (1..=100).map(session).collect();
    let answers = [&sessions[..50], &sessions[50..100], &sessions[100..]]
        .into_iter()
        .map(Value::from)
        .chain(sessions.chunks(50).map(|chunk| {
            let results = chunk.iter().map(|session| {
                json!({"kind": "Edited", "sessionId": session["sessionId"], "session": session})
            }).collect::<Vec<_>>();
            json!({"results": results})
        }))
        .map(|body| {
            let body = body.to_string();
            format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
        })
        .collect();
    let (endpoint, served) = support::serve(answers).await;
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
            .args(["session", "archive", "--state", "Idle"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
    assert_eq!(output.status.code(), Some(0));
    let archives = sessions.chunks(50).map(|chunk| {
        let ids = chunk.iter().map(|session| &session["sessionId"]).collect::<Vec<_>>();
        format!(
            r#"POST /v1/sessions/bulk-edit HTTP/1.1 {{"edit":{{"kind":"Archive"}},"sessionIds":{}}}"#,
            json!(ids)
        )
    });
    assert_eq!(
        served.await.unwrap(),
        [
            "GET /v1/sessions?limit=50&state=Idle HTTP/1.1".to_string(),
            "GET /v1/sessions?after=50%3A00000000-0000-4000-8000-000000000050&limit=50&state=Idle HTTP/1.1".to_string(),
            "GET /v1/sessions?after=100%3A00000000-0000-4000-8000-000000000100&limit=50&state=Idle HTTP/1.1"
                .to_string(),
        ]
        .into_iter()
        .chain(archives)
        .collect::<Vec<_>>()
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        Value::from(sessions)
    );
}

#[tokio::test]
async fn session_archive_reports_the_first_batch_when_the_second_is_rate_limited() {
    let sessions: Vec<Value> = (1..=51).map(session).collect();
    let mut results = sessions[..50]
        .iter()
        .map(|session| json!({"kind": "Edited", "sessionId": session["sessionId"], "session": session}))
        .collect::<Vec<_>>();
    results[49] = json!({"kind": "Refused", "sessionId": sessions[49]["sessionId"], "problem": {
        "code": "SessionNotStopped", "title": "Session not stopped", "detail": "the session is Running",
        "fix": "Wait until it reads Idle"
    }});
    let limited = json!({
        "code": "RateLimited", "title": "Too many writes", "detail": "the tenant spent its writes",
        "fix": "Try again in a minute"
    });
    let answers = [("200 OK", json!({"results": results})), ("429 Too Many Requests", limited)]
        .map(|(status, body)| {
            let body = body.to_string();
            format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
        })
        .to_vec();
    let (endpoint, served) = support::serve(answers).await;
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
            .args(["session", "archive"])
            .args(sessions.iter().map(|session| session["sessionId"].as_str().unwrap()))
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(served.await.unwrap().len(), 2);
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        Value::from(&sessions[..49])
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "session 00000000-0000-4000-8000-000000000050: Session not stopped: the session is Running. Wait until it reads Idle\n\
         tumpel: Too many writes: the tenant spent its writes. Try again in a minute\n"
    );
    assert_eq!(output.status.code(), Some(1));
}

#[tokio::test]
async fn session_list_keeps_filters_and_prints_total_once_across_pages() {
    let mut first = session(2);
    let mut second = session(1);
    for row in [&mut first, &mut second] {
        row["lastTurn"].as_object_mut().unwrap().remove("prompt");
        row["tags"] = json!(["nightly"]);
    }
    let answers = [
        json!({"items": [first], "nextCursor": "2:00000000-0000-4000-8000-000000000002", "total": 3}),
        json!({"items": [second], "nextCursor": null, "total": 3}),
    ]
    .into_iter()
    .map(|page| {
        let body = page.to_string();
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    })
    .collect();
    let (endpoint, served) = support::serve(answers).await;
    let directory = tempfile::tempdir().unwrap();
    let credentials = directory.path().join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    let output = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new(env!("CARGO_BIN_EXE_tumpel"))
            .env_clear()
            .env("TUMPEL_ENDPOINT", endpoint)
            .env("TUMPEL_ENV_FILE", credentials)
            .current_dir(directory.path())
            .args(["session", "list", "--state", "Idle", "--tag", "nightly"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "00000000-0000-4000-8000-000000000002\n00000000-0000-4000-8000-000000000001\nMatching sessions: 3\n"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!([first, second])
    );
    assert_eq!(
        served.await.unwrap(),
        [
            "GET /v1/sessions?limit=50&state=Idle&tag=nightly HTTP/1.1",
            "GET /v1/sessions?after=2%3A00000000-0000-4000-8000-000000000002&limit=50&state=Idle&tag=nightly HTTP/1.1",
        ]
    );
}
