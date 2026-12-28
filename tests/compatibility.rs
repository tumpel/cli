mod support;

use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;
use tokio_tungstenite::tungstenite::Message;

const ID: &str = "00000000-0000-4000-8000-000000000001";
const OTHER_ID: &str = "00000000-0000-4000-8000-000000000002";
const THIRD_ID: &str = "00000000-0000-4000-8000-000000000003";

async fn cli(endpoint: &str, directory: &Path, args: &[&str], code: i32, warns: bool, lines: &str) -> String {
    let credentials = directory.join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    let output = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new(env!("CARGO_BIN_EXE_tumpel"))
            .env_clear()
            .env("TUMPEL_ENDPOINT", endpoint)
            .env("TUMPEL_ENV_FILE", credentials)
            .current_dir(directory)
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(code), "{args:?}: {stderr}");
    let expected = if warns {
        format!("the server sent a response this CLI doesn't recognise, please update the CLI: curl -fsSL {endpoint}/v1/releases/install.sh | sh\n{lines}")
    } else {
        lines.to_string()
    };
    assert_eq!(stderr, expected);
    String::from_utf8(output.stdout).unwrap()
}

fn ok(body: &Value) -> String {
    let body = body.to_string();
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

async fn http(args: &[&str], answers: &[(&str, &Value)], code: i32, warns: bool, lines: &str) -> String {
    let responses = answers.iter().map(|(_, body)| ok(body)).collect();
    let (endpoint, served) = support::serve(responses).await;
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("tenant.json"),
        r#"{"personas":[],"secretSets":[],"hosts":[]}"#,
    )
    .unwrap();
    let stdout = cli(&endpoint, directory.path(), args, code, warns, lines).await;
    let requests: Vec<&str> = answers.iter().map(|(request, _)| *request).collect();
    assert_eq!(served.await.unwrap(), requests);
    stdout
}

#[tokio::test]
async fn session_list_preserves_known_and_future_rows_in_order() {
    let body = json!([
        {
            "state": "Idle", "sessionId": ID, "tenantId": ID, "principalId": ID,
            "personaId": ID, "boxId": ID, "hostId": ID, "harness": "Codex", "harnessVersion": "1.0",
            "model": "test-model", "origin": {"kind": "Prompt"}, "tags": [],
            "startedBy": {"kind": "Person", "principalId": ID},
            "repository": "https://github.com/example/project", "boxRetention": "Warm", "boxMemoryMib": 4096,
            "lastTurnId": ID, "lastTurnAt": "2026-11-24T00:00:00Z", "lastTurnState": "Offered",
            "lastTurn": {"state": "Offered", "turnId": ID, "sessionId": ID, "tenantId": ID,
                         "boxId": ID, "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1},
            "createdAt": 1, "updatedAt": 1
        },
        {"state": "FutureSession", "sessionId": OTHER_ID, "extra": {"ready": true}}
    ]);
    let mut wire = body.clone();
    wire[0]["extra"] = json!("ignored on a known row");
    let stdout = http(
        &["session", "list"],
        &[("GET /v1/sessions?limit=50 HTTP/1.1", &wire)],
        0,
        true,
        &format!("{ID}\n{OTHER_ID}\n"),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

fn named_session() -> Value {
    json!({
        "state": "Idle", "sessionId": OTHER_ID, "name": "wise owl", "tenantId": ID, "principalId": ID,
        "personaId": ID, "boxId": ID, "hostId": ID, "harness": "Codex", "harnessVersion": "1.0",
        "model": "test-model", "origin": {"kind": "Prompt"}, "tags": [],
        "startedBy": {"kind": "Person", "principalId": ID},
        "repository": "https://github.com/example/project", "boxRetention": "Warm", "boxMemoryMib": 4096,
        "lastTurnId": ID, "lastTurnAt": "2026-11-24T00:00:00Z", "lastTurnState": "Offered",
        "lastTurn": {"state": "Offered", "turnId": ID, "sessionId": OTHER_ID, "tenantId": ID,
                     "boxId": ID, "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1},
        "createdAt": 1, "updatedAt": 1
    })
}

#[tokio::test]
async fn session_get_reads_a_session_by_name_and_shows_the_name_beside_its_session_id() {
    let stdout = http(
        &["session", "get", "Wise Owl"],
        &[("GET /v1/sessions/Wise%20Owl HTTP/1.1", &named_session())],
        0,
        false,
        &format!("wise owl ({OTHER_ID})\n"),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), named_session());
}

#[tokio::test]
async fn crew_get_prints_a_member_without_a_model_without_the_update_message() {
    let crew = json!({
        "crewId": ID, "tenantId": ID, "name": "web", "foremanPersonaId": ID,
        "members": [{"personaId": ID, "description": "Docs"}],
        "picker": {"kind": "Foreman"}, "createdAt": 1, "updatedAt": 1
    });
    let stdout = http(
        &["crew", "get", ID],
        &[(&format!("GET /v1/crews/{ID} HTTP/1.1"), &crew)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), crew);
}

#[tokio::test]
async fn events_wait_prints_a_refused_start_without_a_model_without_the_update_message() {
    let refused = json!({
        "event": "StartRefused", "eventId": 1, "tenantId": ID, "createdAt": 1, "operation": "Start",
        "refusal": {"code": "NoHostAvailable", "detail": "No host is online"}, "personaId": ID,
        "caller": {"kind": "Person", "principalId": ID}, "crewTags": []
    });
    let stdout = streamed(
        &["events", "wait", "--timeout-seconds", "5"],
        vec![
            Step::Answer(
                "GET /v1/events HTTP/1.1".to_string(),
                json!({"events": [], "lastEventId": 0}),
            ),
            Step::Open("/v1/events?afterEventId=0".to_string()),
            Step::Send(Message::text(refused.to_string())),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), refused);
}

#[tokio::test]
async fn session_get_and_list_print_a_waiting_and_a_failed_queued_start_without_an_update_message() {
    let waiting = json!({
        "state": "Queued", "sessionId": ID, "tenantId": ID, "principalId": ID,
        "personaId": ID, "harness": "Codex", "harnessVersion": "1.0",
        "model": "test-model", "origin": {"kind": "Prompt"}, "tags": [],
        "startedBy": {"kind": "Person", "principalId": ID},
        "repository": "https://github.com/example/project", "boxRetention": "Warm", "boxMemoryMib": 4096,
        "lastTurnId": ID, "lastTurnAt": "2026-11-24T00:00:00Z", "lastTurnState": "Offered",
        "lastTurn": {"state": "Offered", "turnId": ID, "sessionId": ID, "tenantId": ID,
                     "boxId": ID, "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1},
        "createdAt": 1, "updatedAt": 1
    });
    let failed = json!({
        "state": "Queued", "sessionId": OTHER_ID, "tenantId": ID, "principalId": ID,
        "personaId": ID, "harness": "Codex", "harnessVersion": "1.0",
        "model": "test-model", "origin": {"kind": "Prompt"}, "tags": [],
        "startedBy": {"kind": "Person", "principalId": ID},
        "repository": "https://github.com/example/project", "boxRetention": "Warm", "boxMemoryMib": 4096,
        "lastTurnId": OTHER_ID, "lastTurnAt": "2026-11-24T00:00:00Z", "lastTurnState": "Failed",
        "lastTurn": {"state": "Failed", "reason": "PoolExhausted", "detail": "No host can take this box any more.",
                     "failedAt": "2026-11-24T00:00:00Z", "turnId": OTHER_ID, "sessionId": OTHER_ID, "tenantId": ID,
                     "boxId": ID, "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1},
        "createdAt": 2, "updatedAt": 2
    });
    let stdout = http(
        &["session", "get", ID],
        &[(&format!("GET /v1/sessions/{ID} HTTP/1.1"), &waiting)],
        0,
        false,
        &format!("{ID}\n"),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), waiting);
    let both = json!([waiting, failed]);
    let stdout = http(
        &["session", "list", "--state", "Queued"],
        &[("GET /v1/sessions?limit=50&state=Queued HTTP/1.1", &both)],
        0,
        false,
        &format!("{ID}\n{OTHER_ID}\n"),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), both);
}

#[tokio::test]
async fn session_archive_looks_up_each_name_once_before_archiving_by_session_id() {
    let mut calm = named_session();
    calm["sessionId"] = json!(THIRD_ID);
    calm["lastTurn"]["sessionId"] = json!(THIRD_ID);
    calm["name"] = json!("calm crow");
    let archived = |session: &Value| {
        let mut archived = session.clone();
        archived["state"] = json!("Archived");
        archived.as_object_mut().unwrap().remove("name");
        archived
    };
    let bulk = json!({"results": [
        {"kind": "Edited", "sessionId": OTHER_ID, "session": archived(&named_session())},
        {"kind": "Edited", "sessionId": THIRD_ID, "session": archived(&calm)}
    ]});
    let stdout = http(
        &["session", "archive", "wise owl", "calm crow", "Wise Owl"],
        &[
            ("GET /v1/sessions/wise%20owl HTTP/1.1", &named_session()),
            ("GET /v1/sessions/calm%20crow HTTP/1.1", &calm),
            (&format!(r#"POST /v1/sessions/bulk-edit HTTP/1.1 {{"edit":{{"kind":"Archive"}},"sessionIds":["{OTHER_ID}","{THIRD_ID}"]}}"#), &bulk),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap(),
        json!([archived(&named_session()), archived(&calm), archived(&named_session())])
    );
}

#[tokio::test]
async fn session_transcript_follow_reads_again_once_the_stream_is_open_and_at_each_new_batch() {
    let page = |cursor: i64, text: Option<&str>, finished: bool| {
        let lines: Vec<Value> = text
            .into_iter()
            .map(|text| {
                json!({"createdAt": 1, "lineSeq": cursor, "sessionId": OTHER_ID, "tenantId": ID,
                       "text": text, "turnId": ID})
            })
            .collect();
        json!({"form": "Raw", "cursor": cursor, "finished": finished, "sessionState": "Running", "lines": lines})
    };
    let read = |after: i64, page: Value| {
        Step::Answer(
            format!("GET /v1/sessions/{OTHER_ID}/transcript?after={after}&compact=false HTTP/1.1"),
            page,
        )
    };
    let follows = json!([{"sessionId": OTHER_ID, "compact": false}]);
    let stream = format!("/v1/events?sessionId={OTHER_ID}&transcripts=true");
    let stdout = streamed(
        &["session", "transcript", "wise owl", "--follow"],
        vec![
            Step::Answer("GET /v1/sessions/wise%20owl HTTP/1.1".to_string(), named_session()),
            read(0, page(1, Some("before the stream"), false)),
            read(1, page(1, None, false)),
            Step::Open(stream.clone()),
            Step::Receive(json!({"type": "TranscriptFollow", "sessions": follows})),
            Step::Send(Message::text(
                json!({"event": "EventsReady", "lastEventId": 7}).to_string(),
            )),
            Step::Send(Message::text(
                json!({"event": "TranscriptFollowing", "sessions": follows}).to_string(),
            )),
            read(1, page(2, Some("while the stream opened"), false)),
            read(2, page(2, None, false)),
            Step::Send(Message::text(
                json!({"event": "TranscriptAppended", "sessionId": OTHER_ID, "turnId": ID, "after": 2,
                       "page": page(3, Some("on the stream"), false)})
                .to_string(),
            )),
            read(2, page(3, Some("on the stream"), false)),
            read(3, page(3, None, false)),
            Step::Send(Message::text(
                json!({"event": "TranscriptAppended", "sessionId": OTHER_ID, "turnId": ID, "after": 2,
                       "page": page(3, Some("on the stream"), false)})
                .to_string(),
            )),
            Step::Send(Message::Close(None)),
            read(3, page(4, Some("while the stream was lost"), false)),
            read(4, page(4, None, false)),
            Step::Open(stream),
            Step::Receive(json!({"type": "TranscriptFollow", "sessions": follows})),
            Step::Send(Message::text(
                json!({"event": "TranscriptFollowing", "sessions": follows}).to_string(),
            )),
            read(4, page(4, None, false)),
            Step::Send(Message::text(
                json!({"event": "TurnCompleted", "eventId": 8, "tenantId": ID, "createdAt": 1,
                       "turnId": ID, "sessionId": OTHER_ID})
                .to_string(),
            )),
            read(4, page(4, None, true)),
            Step::Answer(format!("GET /v1/sessions/{OTHER_ID} HTTP/1.1"), named_session()),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(
        stdout,
        "before the stream\nwhile the stream opened\non the stream\nwhile the stream was lost\n"
    );
}

#[tokio::test]
async fn persona_update_keeps_every_secret_set_unless_one_is_passed() {
    let persona = |name: &str| {
        json!({"personaId": ID, "tenantId": ID, "name": name, "harness": "Codex",
               "secretSetId": OTHER_ID, "secretSetIds": [OTHER_ID, THIRD_ID], "toolIds": [],
               "boxRetention": "Auto", "connectorIds": [], "files": [], "tumpelMcp": false,
               "createdAt": 1, "updatedAt": 1})
    };
    let renamed = persona("renamed");
    let stdout = http(
        &["persona", "update", ID, "--name", "renamed"],
        &[
            (&format!("GET /v1/personas/{ID} HTTP/1.1"), &persona("reviewer")),
            (&format!(r#"PUT /v1/personas/{ID} HTTP/1.1 {{"boxRetention":"Auto","connectorIds":[],"files":[],"name":"renamed","tumpelMcp":false}}"#), &renamed),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), renamed);
}

#[tokio::test]
async fn persona_update_sends_both_tumpel_mcp_values() {
    for (value, enabled) in [("true", true), ("false", false)] {
        let current = json!({"personaId": ID, "tenantId": ID, "name": "reviewer", "harness": "Codex",
               "secretSetId": OTHER_ID, "secretSetIds": [OTHER_ID, THIRD_ID], "toolIds": [],
               "boxRetention": "Auto", "connectorIds": [], "files": [], "tumpelMcp": !enabled,
               "createdAt": 1, "updatedAt": 1});
        let mut updated = current.clone();
        updated["tumpelMcp"] = json!(enabled);
        let stdout = http(
            &["persona", "update", ID, "--tumpel-mcp", value],
            &[
                (&format!("GET /v1/personas/{ID} HTTP/1.1"), &current),
                (&format!(r#"PUT /v1/personas/{ID} HTTP/1.1 {{"boxRetention":"Auto","connectorIds":[],"files":[],"name":"reviewer","tumpelMcp":{enabled}}}"#), &updated),
            ],
            0,
            false,
            "",
        )
        .await;
        assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), updated);
    }
}

#[tokio::test]
async fn trigger_create_sends_the_session_id_a_name_resolves_to() {
    let trigger = json!({"triggerId": ID, "tenantId": ID, "principalId": ID, "name": "wake-status",
                         "personaId": ID, "model": "test-model", "prompt": "Read", "sessionId": OTHER_ID,
                         "source": {"kind": "GitHub", "event": "status", "conditions": []},
                         "createdAt": 1, "updatedAt": 1});
    let stdout = http(
        &["trigger", "create", "--name", "wake-status", "--source", "GitHub", "--event", "status",
          "--persona-id", ID, "--model", "test-model", "--prompt", "Read", "--session-id", "wise owl"],
        &[
            ("GET /v1/sessions/wise%20owl HTTP/1.1", &named_session()),
            (&format!(r#"POST /v1/triggers HTTP/1.1 {{"model":"test-model","name":"wake-status","personaId":"{ID}","prompt":"Read","sessionId":"{OTHER_ID}","source":{{"conditions":[],"event":"status","kind":"GitHub"}}}}"#), &trigger),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), trigger);
}

#[tokio::test]
async fn session_statuses_sends_every_tag_with_every_page() {
    let newest = json!({
        "sessionId": ID, "label": "wise owl", "state": "Idle", "enteredAt": "2026-11-24T00:00:00Z",
        "personaId": ID, "repository": "https://github.com/example/project", "tags": ["docs", "nightly"],
        "lastTurn": {"state": "Completed", "turnId": ID, "changedAt": "2026-11-24T00:00:00Z"},
        "waitingTurns": 0
    });
    let oldest = json!({
        "sessionId": OTHER_ID, "label": "calm crow", "state": "Idle", "enteredAt": "2026-11-24T00:00:00Z",
        "personaId": ID, "repository": "https://github.com/example/project", "tags": ["docs", "nightly"],
        "lastTurn": {"state": "Failed", "turnId": ID, "changedAt": "2026-11-24T00:00:00Z", "reason": "TurnTimedOut"},
        "waitingTurns": 0
    });
    let stdout = http(
        &["session", "statuses", "--tag", "docs", "--tag", "nightly"],
        &[
            (
                "GET /v1/session-statuses?limit=50&tag=docs&tag=nightly HTTP/1.1",
                &json!({"items": [newest], "nextCursor": format!("2:{ID}")}),
            ),
            (
                &format!("GET /v1/session-statuses?after=2%3A{ID}&limit=50&tag=docs&tag=nightly HTTP/1.1"),
                &json!({"items": [oldest], "nextCursor": null}),
            ),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), json!([newest, oldest]));
}

#[tokio::test]
async fn session_set_wake_triggers_sends_the_whole_file_under_the_wake_name() {
    let stored = json!({"wakeName": "pr-123", "triggers": [
        {"triggerId": ID, "tenantId": ID, "principalId": ID, "name": "wake-1", "personaId": ID, "sessionId": OTHER_ID,
         "source": {"kind": "GitHub", "event": "status", "conditions": [{"field": "state", "values": ["success"]}]},
         "createdAt": 1, "updatedAt": 1},
        {"triggerId": OTHER_ID, "tenantId": ID, "principalId": ID, "name": "wake-2", "personaId": ID, "sessionId": OTHER_ID,
         "source": {"kind": "Connector", "connectorId": THIRD_ID, "event": "answer.posted", "conditions": []},
         "createdAt": 1, "updatedAt": 1}
    ]});
    let body = stored.to_string();
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let (endpoint, served) = support::serve(vec![response]).await;
    let wake_set = json!({"triggers": [
        {"prompt": "Read {{sha}}",
         "source": {"kind": "GitHub", "event": "status", "conditions": [{"field": "state", "values": ["success"]}]}},
        {"prompt": "Read the answer",
         "source": {"kind": "Connector", "connectorId": THIRD_ID, "event": "answer.posted", "conditions": []}}
    ]});
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("triggers.json"), wake_set.to_string()).unwrap();
    let stdout = cli(
        &endpoint,
        directory.path(),
        &[
            "session",
            "set-wake-triggers",
            "wise owl",
            "pr-123",
            "--file",
            "triggers.json",
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), stored);
    let requests = served.await.unwrap();
    let (request, sent) = requests[0].split_once(" HTTP/1.1 ").unwrap();
    assert_eq!(request, "PUT /v1/sessions/wise%20owl/wake-triggers/pr-123");
    assert_eq!(serde_json::from_str::<Value>(sent).unwrap(), wake_set);
}

#[tokio::test]
async fn session_transcript_stops_on_a_future_page_form() {
    let stdout = http(
        &["session", "transcript", ID],
        &[(
            &format!("GET /v1/sessions/{ID}/transcript?after=0&compact=false HTTP/1.1"),
            &json!({"form": "FutureTranscript", "lines": [], "cursor": 0, "finished": true}),
        )],
        3,
        true,
        "",
    )
    .await;
    assert!(stdout.is_empty(), "{stdout}");
}

#[tokio::test]
async fn events_wait_prints_a_future_event_after_a_lost_stream() {
    let event = json!({"event": "FutureEvent", "eventId": 2, "tenantId": ID, "createdAt": 1, "extra": true});
    let stdout = streamed(
        &["events", "wait", "--timeout-seconds", "5"],
        vec![
            Step::Answer(
                "GET /v1/events HTTP/1.1".to_string(),
                json!({"events": [], "lastEventId": 1}),
            ),
            Step::Open("/v1/events?afterEventId=1".to_string()),
            Step::Send(Message::Close(None)),
            Step::Open("/v1/events?afterEventId=1".to_string()),
            Step::Send(Message::text(event.to_string())),
        ],
        0,
        true,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), event);
}

#[tokio::test]
async fn events_wait_prints_an_event_that_already_happened_without_a_stream() {
    let event = json!({"event": "HostOffline", "eventId": 2, "tenantId": ID, "hostId": ID, "createdAt": 1});
    let stdout = http(
        &["events", "wait", "--after-event-id", "1", "--timeout-seconds", "0"],
        &[(
            "GET /v1/events?afterEventId=1 HTTP/1.1",
            &json!({"events": [event], "lastEventId": 2}),
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), event);
}

#[tokio::test]
async fn events_wait_stops_at_its_timeout_while_the_stream_stays_silent() {
    let other = json!({"event": "TurnStarted", "eventId": 2, "tenantId": ID, "createdAt": 1,
                       "turnId": OTHER_ID, "sessionId": ID});
    let stdout = streamed(
        &["events", "wait", "--turn-id", ID, "--timeout-seconds", "1"],
        vec![
            Step::Answer(
                "GET /v1/events HTTP/1.1".to_string(),
                json!({"events": [], "lastEventId": 1}),
            ),
            Step::Open("/v1/events?afterEventId=1".to_string()),
            Step::Send(Message::text(other.to_string())),
        ],
        1,
        false,
        "tumpel: No matching event happened within 1 seconds. Run the command again to keep waiting.\n",
    )
    .await;
    assert!(stdout.is_empty(), "{stdout}");
}

enum Step {
    Answer(String, Value),
    Open(String),
    Receive(Value),
    Send(Message),
}

async fn streamed(args: &[&str], steps: Vec<Step>, code: i32, warns: bool, lines: &str) -> String {
    use futures_util::{SinkExt, StreamExt};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let served = tokio::spawn(async move {
        let mut websocket = None;
        for step in steps {
            match step {
                Step::Answer(request, body) => {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    assert_eq!(support::answer(&mut stream, &ok(&body)).await, request);
                }
                Step::Open(uri) => {
                    let (stream, _) = listener.accept().await.unwrap();
                    #[expect(
                        clippy::result_large_err,
                        reason = "the WebSocket handshake callback fixes the error type"
                    )]
                    let accepted =
                        tokio_tungstenite::accept_hdr_async(stream, |request: &Request, response: Response| {
                            assert_eq!(request.uri(), uri.as_str());
                            Ok(response)
                        })
                        .await
                        .unwrap();
                    websocket = Some(accepted);
                }
                Step::Receive(expected) => {
                    let received = websocket.as_mut().unwrap().next().await.unwrap().unwrap();
                    assert_eq!(
                        serde_json::from_str::<Value>(received.to_text().unwrap()).unwrap(),
                        expected
                    );
                }
                Step::Send(frame) => websocket.as_mut().unwrap().send(frame).await.unwrap(),
            }
        }
        (listener, websocket)
    });
    let directory = tempfile::tempdir().unwrap();
    let stdout = cli(&endpoint, directory.path(), args, code, warns, lines).await;
    served.await.unwrap();
    stdout
}

#[tokio::test]
async fn events_follow_resumes_from_the_cursor_after_server_close() {
    let known = json!({"event": "HostOffline", "eventId": 1, "tenantId": ID, "hostId": ID, "createdAt": 1});
    let future = json!({"event": "FutureEvent", "eventId": 2, "tenantId": ID, "createdAt": 1, "extra": true});
    let stdout = streamed(
        &["events", "follow"],
        vec![
            Step::Open("/v1/events".to_string()),
            Step::Send(Message::text(known.to_string())),
            Step::Send(Message::Close(None)),
            Step::Open("/v1/events?afterEventId=1".to_string()),
            Step::Send(Message::text(future.to_string())),
            Step::Send(Message::text("{")),
        ],
        3,
        true,
        "",
    )
    .await;
    assert_eq!(stdout, format!("{known}\n{future}\n"));
}

#[tokio::test]
async fn events_follow_prints_a_changed_shape_and_continues_until_malformed_json() {
    let changed = json!({"event": "HostOffline", "eventId": 1, "tenantId": ID, "hostId": {"id": ID}, "createdAt": 1});
    let known = json!({"event": "HostOffline", "eventId": 2, "tenantId": ID, "hostId": ID, "createdAt": 1});
    let stdout = streamed(
        &["events", "follow"],
        vec![
            Step::Open("/v1/events".to_string()),
            Step::Send(Message::text(changed.to_string())),
            Step::Send(Message::text(known.to_string())),
            Step::Send(Message::text("{")),
        ],
        3,
        true,
        "",
    )
    .await;
    assert_eq!(stdout, format!("{changed}\n{known}\n"));
}

#[tokio::test]
async fn host_get_prints_a_future_presence_and_an_older_online_host() {
    let future = json!({"presence": "FuturePresence", "hostId": ID, "extra": true});
    let older = json!({
        "presence": "Online", "hostId": ID, "tenantId": ID, "name": "tumpel-host",
        "state": "Online", "health": "Healthy", "reportedHealth": "Healthy", "labels": [], "architecture": "Amd64",
        "cpuCount": 16, "memoryBytes": 68_719_476_736_u64, "publicKey": "host-key", "supervisorVersion": "1.0.0",
        "channelProtocol": {"state": "Reported", "channelProtocolOldest": 39, "channelProtocolVersion": 43},
        "guestProtocol": {"state": "Reported", "guestProtocolOldest": 1, "guestProtocolVersion": 1},
        "supervisorUpdateStep": {"state": "NotReported"}, "supervisorUpdateFailure": {"state": "NotReported"},
        "memoryOversubscriptionPercent": 25, "heardAt": "2026-12-04T00:00:00Z", "negotiatedChannelProtocol": 43,
        "usage": {"loadAverage": 1.0, "memoryAvailableMib": 34787, "memoryBudgetMib": 36130, "memoryHeldMib": 34816,
                  "diskBudgetMib": 380_000, "diskHeldMib": 360_448},
        "createdAt": 1, "updatedAt": 1
    });
    for body in [future, older] {
        let stdout = http(
            &["host", "get", ID],
            &[(&format!("GET /v1/hosts/{ID} HTTP/1.1"), &body)],
            0,
            true,
            "",
        )
        .await;
        assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
    }
}

#[tokio::test]
async fn host_patch_sends_each_flag_alone_and_prints_a_future_presence() {
    let body = json!({"presence": "FuturePresence", "hostId": ID, "extra": true});
    for (flag, value, sent) in [
        ("--name", "tumpel-host", r#"{"name":"tumpel-host"}"#),
        (
            "--memory-oversubscription-percent",
            "0",
            r#"{"memoryOversubscriptionPercent":0}"#,
        ),
        (
            "--disk-oversubscription-percent",
            "300",
            r#"{"diskOversubscriptionPercent":300}"#,
        ),
        ("--placement", "Paused", r#"{"placement":"Paused"}"#),
    ] {
        let stdout = http(
            &["host", "patch", ID, flag, value],
            &[(&format!("PATCH /v1/hosts/{ID} HTTP/1.1 {sent}"), &body)],
            0,
            true,
            "",
        )
        .await;
        assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
    }
}

#[tokio::test]
async fn host_list_notes_a_paused_host_and_keeps_hosts_with_a_future_or_missing_placement() {
    let open = json!({
        "presence": "Online", "hostId": ID, "tenantId": ID, "name": "open-host",
        "state": "Online", "health": "Healthy", "reportedHealth": "Healthy", "labels": [], "architecture": "Amd64",
        "cpuCount": 16, "memoryBytes": 68_719_476_736_u64, "publicKey": "host-key", "supervisorVersion": "1.0.0",
        "channelProtocol": {"state": "Reported", "channelProtocolOldest": 39, "channelProtocolVersion": 44},
        "guestProtocol": {"state": "Reported", "guestProtocolOldest": 1, "guestProtocolVersion": 1},
        "supervisorUpdateStep": {"state": "NotReported"}, "supervisorUpdateFailure": {"state": "NotReported"},
        "memoryOversubscriptionPercent": 25, "diskOversubscriptionPercent": 0, "heardAt": "2026-12-04T00:00:00Z",
        "negotiatedChannelProtocol": 44,
        "usage": {"loadAverage": 1.0, "memoryAvailableMib": 34787, "memoryBudgetMib": 36130, "memoryHeldMib": 34816,
                  "diskBudgetMib": 380_000, "diskHeldMib": 360_448},
        "createdAt": 1, "updatedAt": 1
    });
    let mut paused = open.clone();
    paused["hostId"] = json!(OTHER_ID);
    paused["name"] = json!("paused-host");
    paused["placement"] = json!("Paused");
    let mut future = open.clone();
    future["hostId"] = json!(THIRD_ID);
    future["name"] = json!("future-host");
    future["placement"] = json!("Draining");
    let capacity = "memory 34816 of 45162 MiB admission budget held (36130 MiB budget, 25% oversubscription), about 5 more 2 GiB or 2 more 4 GiB boxes fit (estimate); disk 360448 of 380000 MiB admission budget held (380000 MiB budget, 0% oversubscription), 0 more 32 GiB box disks fit (reservation estimate)";
    let stdout = http(
        &["host", "list"],
        &[("GET /v1/hosts HTTP/1.1", &json!([open, paused, future]))],
        0,
        true,
        &format!("open-host: {capacity}\npaused-host: {capacity}\npaused-host: paused, takes no new boxes\nfuture-host: {capacity}\n"),
    )
    .await;
    let printed: Vec<Value> = serde_json::from_str(&stdout).unwrap();
    let placements: Vec<Option<&Value>> = printed.iter().map(|host| host.get("placement")).collect();
    assert_eq!(placements, [None, Some(&json!("Paused")), Some(&json!("Draining"))]);
}

#[tokio::test]
async fn config_plan_prints_the_description_of_a_future_action() {
    let stdout = http(&["config", "plan", "tenant.json"], &[(r#"POST /v1/tenant-config/plan HTTP/1.1 {"config":{"hosts":[],"personas":[],"secretSets":[]},"expiryValues":[],"files":[],"secretValues":[]}"#, &json!({"changes": [
            {"action": "Update", "resource": "Persona", "name": "Build", "description": "Update Build"},
            {"action": "FutureAction", "resource": "Persona", "name": "Review", "description": "Migrate Review"}
        ]}))], 0, true, "")
    .await;
    assert_eq!(stdout, "Update Build\nMigrate Review\n");
}

#[tokio::test]
async fn config_apply_stops_when_a_live_persona_file_cannot_be_used_for_a_write() {
    let stdout = http(
        &["config", "apply", "tenant.json"],
        &[(
            "GET /v1/personas HTTP/1.1",
            &json!([{"personaId": ID, "tenantId": ID, "secretSetId": ID, "secretSetIds": [ID], "toolIds": [], "name": "Review", "harness": "Codex",
                 "boxRetention": "Off", "connectorIds": [], "files": [{"kind": "FutureFile", "extra": true}],
                 "tumpelMcp": false, "createdAt": 1, "updatedAt": 1}]),
        )],
        3,
        true,
        "",
    )
    .await;
    assert!(stdout.is_empty(), "{stdout}");
}

#[tokio::test]
async fn turn_get_prints_a_failed_turn_with_a_future_reason() {
    let body = json!({"state": "Failed", "reason": "FutureFailure", "detail": "The box went away",
                      "failedAt": "2026-11-24T00:00:00Z", "turnId": ID, "sessionId": ID, "tenantId": ID,
                      "boxId": ID, "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1});
    let stdout = http(
        &["turn", "get", ID],
        &[(&format!("GET /v1/turns/{ID} HTTP/1.1"), &body)],
        0,
        true,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn subscription_get_prints_a_paused_subscription_with_a_future_reason() {
    let body = json!({"state": "Paused", "reason": {"kind": "FuturePause", "message": "keep this"},
                      "pausedAt": "2026-11-24T00:00:00Z", "subscriptionId": ID, "sessionId": ID, "tenantId": ID,
                      "crewTags": [], "events": ["TurnFailed"], "cursorEventId": 0, "crewFailuresInARow": 0,
                      "deliveryFailuresInARow": 0, "expiresAt": "2026-11-25T00:00:00Z", "goal": "Done",
                      "prompt": "Review", "createdAt": 1, "updatedAt": 1});
    let stdout = http(
        &["subscription", "get", ID],
        &[(&format!("GET /v1/subscriptions/{ID} HTTP/1.1"), &body)],
        0,
        true,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn subscription_create_without_an_event_leaves_the_list_to_the_server() {
    let answered = json!({"state": "Active", "subscriptionId": ID, "sessionId": ID, "tenantId": ID,
                          "crewTags": ["team:web"], "events": ["TurnFailed"], "cursorEventId": 0,
                          "crewFailuresInARow": 0, "deliveryFailuresInARow": 0, "expiresAt": "2026-12-31T00:00:00Z",
                          "goal": "Done", "prompt": "Review", "createdAt": 1, "updatedAt": 1});
    let (endpoint, served) = support::serve(vec![answer(&answered)]).await;
    let directory = tempfile::tempdir().unwrap();
    let args = [
        "subscription",
        "create",
        "--session-id",
        ID,
        "--prompt",
        "Review",
        "--goal",
        "Done",
        "--crew-tag",
        "team:web",
        "--expires-at",
        "2026-12-31T00:00:00Z",
    ];
    let stdout = cli(&endpoint, directory.path(), &args, 0, false, "").await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), answered);
    let requests = served.await.unwrap();
    assert!(requests[0].starts_with("POST /v1/subscriptions HTTP/1.1 {"));
    assert!(!requests[0].contains("events"), "{}", requests[0]);
}

#[tokio::test]
async fn turn_get_prints_a_known_turn_with_an_extra_field_without_the_update_message() {
    let body = json!({"state": "Offered", "turnId": ID, "sessionId": ID, "tenantId": ID, "boxId": ID,
                      "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1});
    let mut wire = body.clone();
    wire["extra"] = json!(true);
    let stdout = http(
        &["turn", "get", ID],
        &[(&format!("GET /v1/turns/{ID} HTTP/1.1"), &wire)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_list_prints_known_triggers_around_a_future_event() {
    let trigger = |id: &str, event: &str| {
        json!({"triggerId": id, "tenantId": ID, "principalId": ID, "name": format!("wake-{event}"),
               "personaId": ID, "model": "test-model", "prompt": "Read {{repository.full_name}}",
               "source": {"kind": "GitHub", "event": event,
                          "conditions": [{"field": "repository.full_name", "values": ["example/project"]}]},
               "createdAt": 1, "updatedAt": 1})
    };
    let mut targeted = trigger(ID, "status");
    targeted["sessionId"] = json!(OTHER_ID);
    let body = json!([targeted, trigger(OTHER_ID, "future_event"), trigger(ID, "push")]);
    let stdout = http(
        &["trigger", "list"],
        &[("GET /v1/triggers HTTP/1.1", &body)],
        0,
        true,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_list_prints_check_suite_and_pull_request_review_triggers_without_the_update_message() {
    let trigger = |event: &str| {
        json!({"triggerId": ID, "tenantId": ID, "principalId": ID, "name": format!("wake-{event}"),
               "personaId": ID, "model": "test-model", "prompt": "Read {{repository.full_name}}",
               "sessionId": OTHER_ID,
               "source": {"kind": "GitHub", "event": event,
                          "conditions": [{"field": "repository.full_name", "values": ["example/project"]}]},
               "createdAt": 1, "updatedAt": 1})
    };
    let body = json!([trigger("check_suite"), trigger("pull_request_review")]);
    let stdout = http(
        &["trigger", "list"],
        &[("GET /v1/triggers HTTP/1.1", &body)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_list_prints_a_repository_trigger_and_a_targeted_and_an_untargeted_connector_trigger() {
    let trigger = |id: &str, source: Value| {
        json!({"triggerId": id, "tenantId": ID, "principalId": ID, "name": format!("trigger-{id}"),
               "personaId": ID, "model": "test-model", "prompt": "Read {{data.answer}}", "source": source,
               "createdAt": 1, "updatedAt": 1})
    };
    let repository = trigger(ID, json!({"kind": "GitHub", "event": "status", "conditions": []}));
    let mut targeted = trigger(
        OTHER_ID,
        json!({"kind": "Connector", "connectorId": THIRD_ID, "event": "answer.posted",
               "conditions": [{"field": "data.sessionId", "values": [OTHER_ID]}]}),
    );
    targeted["sessionId"] = json!(OTHER_ID);
    let untargeted = trigger(
        THIRD_ID,
        json!({"kind": "Connector", "connectorId": THIRD_ID, "event": "answer.posted", "conditions": [],
               "repository": "https://github.com/example/project"}),
    );
    let body = json!([repository, targeted, untargeted]);
    let stdout = http(
        &["trigger", "list"],
        &[("GET /v1/triggers HTTP/1.1", &body)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_create_sends_an_untargeted_connector_trigger_with_its_repository() {
    let source = json!({"kind": "Connector", "connectorId": THIRD_ID, "event": "scrape.requested",
                        "conditions": [{"field": "data.kind", "values": ["full"]}],
                        "repository": "https://github.com/example/project"});
    let body = json!({"triggerId": ID, "tenantId": ID, "principalId": ID, "name": "start-scrape",
                      "personaId": ID, "model": "test-model", "prompt": "Scrape {{data.url}}", "source": source,
                      "createdAt": 1, "updatedAt": 1});
    let request = json!({"model": "test-model", "name": "start-scrape", "personaId": ID,
                         "prompt": "Scrape {{data.url}}", "source": source});
    let stdout = http(
        &[
            "trigger",
            "create",
            "--name",
            "start-scrape",
            "--connector",
            THIRD_ID,
            "--event",
            "scrape.requested",
            "--where",
            "data.kind=full",
            "--persona-id",
            ID,
            "--model",
            "test-model",
            "--prompt",
            "Scrape {{data.url}}",
            "--repository",
            "https://github.com/example/project",
        ],
        &[(&format!("POST /v1/triggers HTTP/1.1 {request}"), &body)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_create_sends_a_cron_schedule_with_its_time_zone_and_repository_and_without_a_model() {
    let request = json!({"name": "morning-review", "personaId": ID,
                         "prompt": "Review yesterday",
                         "source": {"kind": "Schedule", "repository": "https://github.com/example/project",
                                    "when": {"expression": "0 7 * * 1-5", "kind": "Cron", "timeZone": "Europe/Amsterdam"}}});
    let mut body = request.clone();
    body["triggerId"] = json!(ID);
    body["tenantId"] = json!(ID);
    body["principalId"] = json!(ID);
    body["createdAt"] = json!(1);
    body["updatedAt"] = json!(1);
    body["source"]["state"] = json!({"kind": "Armed", "nextRunAt": "2026-12-10T06:00:00Z"});
    body["source"]["lastRun"] = json!({"kind": "Never"});
    let stdout = http(
        &[
            "trigger",
            "create",
            "--name",
            "morning-review",
            "--cron",
            "0 7 * * 1-5",
            "--time-zone",
            "Europe/Amsterdam",
            "--repository",
            "https://github.com/example/project",
            "--persona-id",
            ID,
            "--prompt",
            "Review yesterday",
        ],
        &[(&format!("POST /v1/triggers HTTP/1.1 {request}"), &body)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_create_reads_a_cron_wake_up_without_a_time_zone_in_utc() {
    let request = json!({"model": "test-model", "name": "wake-up", "personaId": ID,
                         "prompt": "Go on", "sessionId": OTHER_ID,
                         "source": {"kind": "Schedule",
                                     "when": {"expression": "30 8 * * 1-5", "kind": "Cron", "timeZone": "UTC"}}});
    let mut body = request.clone();
    body["triggerId"] = json!(ID);
    body["tenantId"] = json!(ID);
    body["principalId"] = json!(ID);
    body["createdAt"] = json!(1);
    body["updatedAt"] = json!(1);
    body["source"]["state"] = json!({"kind": "Armed", "nextRunAt": "2026-12-10T08:30:00Z"});
    body["source"]["lastRun"] = json!({"kind": "Never"});
    let stdout = http(
        &[
            "trigger",
            "create",
            "--name",
            "wake-up",
            "--cron",
            "30 8 * * 1-5",
            "--session-id",
            OTHER_ID,
            "--persona-id",
            ID,
            "--model",
            "test-model",
            "--prompt",
            "Go on",
        ],
        &[(&format!("POST /v1/triggers HTTP/1.1 {request}"), &body)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_create_sends_an_at_schedule_with_the_session_a_handover_name_resolves_to() {
    let request = json!({"handover": {"sessionId": OTHER_ID}, "model": "test-model", "name": "handover",
                         "personaId": ID, "prompt": "Take over from the linked session",
                         "source": {"kind": "Schedule", "repository": "https://github.com/example/project",
                                    "when": {"at": "2026-12-10T07:00:00Z", "kind": "At"}}});
    let mut body = request.clone();
    body["triggerId"] = json!(ID);
    body["tenantId"] = json!(ID);
    body["principalId"] = json!(ID);
    body["createdAt"] = json!(1);
    body["updatedAt"] = json!(1);
    body["source"]["state"] = json!({"kind": "Armed", "nextRunAt": "2026-12-10T07:00:00Z"});
    body["source"]["lastRun"] = json!({"kind": "Never"});
    let stdout = http(
        &[
            "trigger",
            "create",
            "--name",
            "handover",
            "--at",
            "2026-12-10T07:00:00Z",
            "--handover-from",
            "wise owl",
            "--repository",
            "https://github.com/example/project",
            "--persona-id",
            ID,
            "--model",
            "test-model",
            "--prompt",
            "Take over from the linked session",
        ],
        &[
            ("GET /v1/sessions/wise%20owl HTTP/1.1", &named_session()),
            (&format!("POST /v1/triggers HTTP/1.1 {request}"), &body),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_pause_and_resume_print_the_schedule_state() {
    let paused = json!({"triggerId": ID, "tenantId": ID, "principalId": ID, "name": "morning-review",
                            "personaId": ID, "model": "test-model", "prompt": "Review yesterday",
                            "source": {"kind": "Schedule", "repository": "https://github.com/example/project",
                                       "when": {"expression": "0 7 * * 1-5", "kind": "Cron", "timeZone": "Europe/Amsterdam"},
                                       "state": {"kind": "Paused", "pausedAt": "2026-12-10T09:00:00Z"},
                                       "lastRun": {"kind": "Never"}},
                            "createdAt": 1, "updatedAt": 1});
    let mut armed = paused.clone();
    armed["source"]["state"] = json!({"kind": "Armed", "nextRunAt": "2026-12-11T06:00:00Z"});
    let stdout = http(
        &["trigger", "pause", ID],
        &[(&format!("POST /v1/triggers/{ID}/pause HTTP/1.1"), &paused)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), paused);
    let stdout = http(
        &["trigger", "resume", ID],
        &[(&format!("POST /v1/triggers/{ID}/resume HTTP/1.1"), &armed)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), armed);
}

#[tokio::test]
async fn trigger_list_prints_schedule_states_next_runs_and_last_runs() {
    let cron = json!({"triggerId": ID, "tenantId": ID, "principalId": ID, "name": "morning-review",
                      "personaId": ID, "model": "test-model", "prompt": "Review yesterday",
                      "source": {"kind": "Schedule", "repository": "https://github.com/example/project",
                                 "when": {"expression": "0 7 * * 1-5", "kind": "Cron", "timeZone": "Europe/Amsterdam"},
                                 "state": {"kind": "Armed", "nextRunAt": "2026-12-10T06:00:00Z"},
                                 "lastRun": {"kind": "Ran", "dueAt": "2026-12-09T06:00:00Z",
                                             "firedAt": "2026-12-09T06:00:05Z"}},
                      "createdAt": 1, "updatedAt": 1});
    let at = json!({"triggerId": OTHER_ID, "tenantId": ID, "principalId": ID, "name": "wake-up",
                    "personaId": ID, "model": "test-model", "prompt": "Go on", "sessionId": THIRD_ID,
                    "source": {"kind": "Schedule",
                               "when": {"at": "2026-12-10T07:00:00Z", "kind": "At"},
                               "state": {"kind": "Paused", "pausedAt": "2026-12-09T18:00:00Z"},
                               "lastRun": {"kind": "Never"}},
                    "createdAt": 1, "updatedAt": 1});
    let body = json!([cron, at]);
    let stdout = http(
        &["trigger", "list"],
        &[("GET /v1/triggers HTTP/1.1", &body)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_test_matches_a_connector_trigger_drafted_from_flags_on_the_session_a_name_resolves_to() {
    let payload = json!({"data": {"sessionId": OTHER_ID, "answer": "yes"}});
    let payload_file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(payload_file.path(), payload.to_string()).unwrap();
    let request = json!({"kind": "Draft", "payload": payload, "trigger": {
        "model": "test-model", "name": "wake-answer", "personaId": ID, "prompt": "Read {{data.answer}}",
        "sessionId": OTHER_ID,
        "source": {"kind": "Connector", "connectorId": THIRD_ID, "event": "answer.posted",
                   "conditions": [{"field": "data.sessionId", "values": [OTHER_ID]}]}}});
    let result = json!({"matched": true, "missingFields": [], "prompt": "Read yes",
                        "conditions": [{"field": "data.sessionId", "values": [OTHER_ID], "actual": [OTHER_ID], "holds": true}]});
    let stdout = http(
        &[
            "trigger",
            "test",
            "--name",
            "wake-answer",
            "--connector",
            THIRD_ID,
            "--event",
            "answer.posted",
            "--where",
            &format!("data.sessionId={OTHER_ID}"),
            "--persona-id",
            ID,
            "--model",
            "test-model",
            "--prompt",
            "Read {{data.answer}}",
            "--session",
            "wise owl",
            "--payload-file",
            payload_file.path().to_str().unwrap(),
        ],
        &[
            ("GET /v1/sessions/wise%20owl HTTP/1.1", &named_session()),
            (&format!("POST /v1/triggers/test HTTP/1.1 {request}"), &result),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), result);
}

#[tokio::test]
async fn connector_get_prints_the_webhook_catalog_without_the_update_message() {
    let body = json!({"auth": "Static", "connectorId": THIRD_ID, "createdAt": 1, "name": "recall",
                      "status": {"state": "NotConnected"}, "tenantId": ID, "updatedAt": 1,
                      "url": "https://example.com/mcp",
                      "webhook": {"state": "Registered", "events": ["answer.posted"], "updatedAt": 2}});
    let stdout = http(
        &["connector", "get", THIRD_ID],
        &[(&format!("GET /v1/connectors/{THIRD_ID} HTTP/1.1"), &body)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_create_sends_the_session_id_and_prints_the_echoed_target() {
    let body = json!({"triggerId": ID, "tenantId": ID, "principalId": ID, "name": "wake-status",
                      "personaId": ID, "model": "test-model", "prompt": "Read {{sha}}", "sessionId": OTHER_ID,
                      "source": {"kind": "GitHub", "event": "status", "conditions": []},
                      "createdAt": 1, "updatedAt": 1});
    let stdout = http(&["trigger", "create", "--name", "wake-status", "--source", "GitHub", "--event", "status",
          "--persona-id", ID, "--model", "test-model", "--prompt", "Read {{sha}}", "--session-id", OTHER_ID], &[(&format!(r#"POST /v1/triggers HTTP/1.1 {{"model":"test-model","name":"wake-status","personaId":"{ID}","prompt":"Read {{{{sha}}}}","sessionId":"{OTHER_ID}","source":{{"conditions":[],"event":"status","kind":"GitHub"}}}}"#), &body)], 0, false, "")
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn trigger_create_sends_the_session_id_from_a_file() {
    let body = json!({"triggerId": ID, "tenantId": ID, "principalId": ID, "name": "wake-status",
                      "personaId": ID, "model": "test-model", "prompt": "Read {{sha}}", "sessionId": OTHER_ID,
                      "source": {"kind": "GitHub", "event": "status", "conditions": []},
                      "createdAt": 1, "updatedAt": 1});
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.to_string().len()
    );
    let (endpoint, served) = support::serve(vec![response]).await;
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("trigger.json"),
        json!({"name": "wake-status", "personaId": ID, "model": "test-model", "prompt": "Read {{sha}}",
               "sessionId": OTHER_ID, "source": {"kind": "GitHub", "event": "status", "conditions": []}})
        .to_string(),
    )
    .unwrap();
    let stdout = cli(
        &endpoint,
        directory.path(),
        &["trigger", "create", "--file", "trigger.json"],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
    assert_eq!(
        served.await.unwrap(),
        [format!(
            r#"POST /v1/triggers HTTP/1.1 {{"model":"test-model","name":"wake-status","personaId":"{ID}","prompt":"Read {{{{sha}}}}","sessionId":"{OTHER_ID}","source":{{"conditions":[],"event":"status","kind":"GitHub"}}}}"#
        )]
    );
}

#[tokio::test]
async fn trigger_create_prints_a_forbidden_target_plainly() {
    let problem = json!({"code": "Forbidden", "title": "Forbidden",
                         "detail": "A turn token creates a trigger only for its own session",
                         "fix": "Pass the sessionId of the session this turn runs in"});
    let response = format!(
        "HTTP/1.1 403 Forbidden\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{problem}",
        problem.to_string().len()
    );
    let (endpoint, served) = support::serve(vec![response]).await;
    let directory = tempfile::tempdir().unwrap();
    let credentials = directory.path().join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tumpel"))
        .env_clear()
        .env("TUMPEL_ENDPOINT", &endpoint)
        .env("TUMPEL_ENV_FILE", credentials)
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
            OTHER_ID,
        ])
        .output()
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "tumpel: Forbidden: A turn token creates a trigger only for its own session. Pass the sessionId of the session this turn runs in\n"
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "");
    assert_eq!(served.await.unwrap().len(), 1);
}

#[tokio::test]
async fn trigger_create_prints_a_reached_trigger_limit_plainly() {
    let problem = json!({"code": "TriggerLimitReached", "title": "Trigger limit reached",
                         "detail": "The session already has 10 targeted triggers",
                         "fix": "Delete one of its triggers first"});
    let response = format!(
        "HTTP/1.1 409 Conflict\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{problem}",
        problem.to_string().len()
    );
    let (endpoint, served) = support::serve(vec![response]).await;
    let directory = tempfile::tempdir().unwrap();
    let credentials = directory.path().join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tumpel"))
        .env_clear()
        .env("TUMPEL_ENDPOINT", &endpoint)
        .env("TUMPEL_ENV_FILE", credentials)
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
            OTHER_ID,
        ])
        .output()
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "tumpel: Trigger limit reached: The session already has 10 targeted triggers. Delete one of its triggers first\n"
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "");
    assert_eq!(served.await.unwrap().len(), 1);
}

#[tokio::test]
async fn persona_create_sends_max_idle_seconds_only_when_the_flag_is_given() {
    let created = json!({"personaId": ID, "tenantId": ID, "name": "foreman", "harness": "Codex",
                         "secretSetId": ID, "secretSetIds": [ID], "toolIds": [], "boxRetention": "Auto",
                         "connectorIds": [], "files": [], "tumpelMcp": false, "createdAt": 1, "updatedAt": 1});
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
    let stdout = http(
        &create,
        &[(&format!(r#"POST /v1/personas HTTP/1.1 {{"connectorIds":[],"harness":"Codex","name":"foreman","secretSetId":"{ID}"}}"#), &created)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), created);
    let mut cleared = created.clone();
    cleared["maxIdleSeconds"] = json!(0);
    http(
        &[&create[..], &["--max-idle-seconds", "0"]].concat(),
        &[(&format!(r#"POST /v1/personas HTTP/1.1 {{"connectorIds":[],"harness":"Codex","maxIdleSeconds":0,"name":"foreman","secretSetId":"{ID}"}}"#), &cleared)],
        0,
        false,
        "",
    )
    .await;
}

#[tokio::test]
async fn persona_update_sends_max_idle_seconds_only_when_the_flag_is_given() {
    let current = json!({"personaId": ID, "tenantId": ID, "name": "foreman", "harness": "Codex",
                         "secretSetId": ID, "secretSetIds": [ID], "toolIds": [], "boxRetention": "Warm",
                         "connectorIds": [], "files": [], "tumpelMcp": false, "maxIdleSeconds": 600,
                         "createdAt": 1, "updatedAt": 1});
    http(
        &["persona", "update", ID, "--name", "foreman"],
        &[
            (&format!("GET /v1/personas/{ID} HTTP/1.1"), &current),
            (&format!(r#"PUT /v1/personas/{ID} HTTP/1.1 {{"boxRetention":"Warm","connectorIds":[],"files":[],"name":"foreman","tumpelMcp":false}}"#), &current),
        ],
        0,
        false,
        "",
    )
    .await;
    http(
        &["persona", "update", ID, "--max-idle-seconds", "0"],
        &[
            (&format!("GET /v1/personas/{ID} HTTP/1.1"), &current),
            (&format!(r#"PUT /v1/personas/{ID} HTTP/1.1 {{"boxRetention":"Warm","connectorIds":[],"files":[],"maxIdleSeconds":0,"name":"foreman","tumpelMcp":false}}"#), &current),
        ],
        0,
        false,
        "",
    )
    .await;
}

#[tokio::test]
async fn persona_patch_sends_max_idle_seconds_only_when_the_flag_is_given() {
    let patched = json!({"personaId": ID, "tenantId": ID, "name": "foreman", "harness": "Codex",
                         "secretSetId": ID, "secretSetIds": [ID], "toolIds": [], "boxRetention": "Warm",
                         "connectorIds": [], "files": [], "tumpelMcp": false, "createdAt": 1, "updatedAt": 1});
    http(
        &["persona", "patch", ID, "--name", "foreman"],
        &[(
            &format!(r#"PATCH /v1/personas/{ID} HTTP/1.1 {{"name":"foreman"}}"#),
            &patched,
        )],
        0,
        false,
        "",
    )
    .await;
    http(
        &["persona", "patch", ID, "--max-idle-seconds", "0"],
        &[(
            &format!(r#"PATCH /v1/personas/{ID} HTTP/1.1 {{"maxIdleSeconds":0}}"#),
            &patched,
        )],
        0,
        false,
        "",
    )
    .await;
}

#[tokio::test]
async fn config_init_writes_max_idle_seconds_only_above_zero() {
    let personas = json!([
        {"personaId": ID, "tenantId": ID, "name": "absent", "harness": "Codex", "secretSetId": ID,
         "secretSetIds": [ID], "toolIds": [], "boxRetention": "Warm", "connectorIds": [], "files": [],
         "tumpelMcp": false, "createdAt": 1, "updatedAt": 1},
        {"personaId": ID, "tenantId": ID, "name": "zero", "harness": "Codex", "secretSetId": ID,
         "secretSetIds": [ID], "toolIds": [], "boxRetention": "Warm", "connectorIds": [], "files": [],
         "tumpelMcp": false, "maxIdleSeconds": 0, "createdAt": 1, "updatedAt": 1},
        {"personaId": ID, "tenantId": ID, "name": "limited", "harness": "Codex", "secretSetId": ID,
         "secretSetIds": [ID], "toolIds": [], "boxRetention": "Warm", "connectorIds": [], "files": [],
         "tumpelMcp": false, "maxIdleSeconds": 600, "createdAt": 1, "updatedAt": 1},
        {"personaId": ID, "tenantId": ID, "name": "negative", "harness": "Codex", "secretSetId": ID,
         "secretSetIds": [ID], "toolIds": [], "boxRetention": "Warm", "connectorIds": [], "files": [],
         "tumpelMcp": false, "maxIdleSeconds": i32::MIN, "createdAt": 1, "updatedAt": 1}
    ]);
    let secret_sets =
        json!([{"secretSetId": ID, "tenantId": ID, "name": "github", "keys": [], "createdAt": 1, "updatedAt": 1}]);
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("tumpel.json");
    http(
        &["config", "init", file.to_str().unwrap()],
        &[
            ("GET /v1/personas HTTP/1.1", &personas),
            ("GET /v1/secret-sets HTTP/1.1", &json!({"items": [], "nextCursor": "set-page"})),
            ("GET /v1/secret-sets?after=set-page HTTP/1.1", &json!({"items": secret_sets, "nextCursor": null})),
            ("GET /v1/hosts HTTP/1.1", &json!([])),
            ("GET /v1/connectors HTTP/1.1", &json!([])),
            ("GET /v1/triggers HTTP/1.1", &json!([])),
            (
                "GET /v1/session-lifecycle HTTP/1.1",
                &json!({"timeouts": {"idleSeconds": 60, "suspendedSeconds": 120, "stoppedSeconds": 180},
                        "resolved": {"idleSeconds": 60, "suspendedSeconds": 120, "stoppedSeconds": 180}}),
            ),
        ],
        0,
        false,
        &format!("wrote {}; export the environment variables its secret sets name, and put each persona file's bytes at the from path it names, before tumpel config apply\n", file.display()),
    )
    .await;
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        written["sessionLifecycle"],
        json!({"idleSeconds": 60, "suspendedSeconds": 120, "stoppedSeconds": 180})
    );
    let limits: Vec<Option<&Value>> = written["personas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|persona| persona.get("maxIdleSeconds"))
        .collect();
    assert_eq!(limits, [None, None, Some(&json!(600)), None]);
}

#[tokio::test]
async fn secret_set_list_reads_legacy_arrays_and_continues_after_an_unknown_member() {
    let first = json!({
        "secretSetId": ID, "tenantId": ID, "name": "first", "keys": [],
        "createdAt": 1, "updatedAt": 1
    });
    let second = json!({
        "secretSetId": OTHER_ID, "tenantId": ID, "name": "second",
        "keys": [{ "kind": "FutureMember", "name": "KEY", "updatedAt": 1 }],
        "createdAt": 1, "updatedAt": 1
    });
    let third = json!({
        "secretSetId": THIRD_ID, "tenantId": ID, "name": "third", "keys": [],
        "createdAt": 1, "updatedAt": 1
    });
    let args = ["secret-set", "list"];
    let legacy = json!([first]);
    let output = http(&args, &[("GET /v1/secret-sets HTTP/1.1", &legacy)], 0, false, "").await;
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap(), legacy);

    let output = http(
        &args,
        &[
            (
                "GET /v1/secret-sets HTTP/1.1",
                &json!({ "items": [first], "nextCursor": "page-2" }),
            ),
            (
                "GET /v1/secret-sets?after=page-2 HTTP/1.1",
                &json!({ "items": [second], "nextCursor": "page-3" }),
            ),
            (
                "GET /v1/secret-sets?after=page-3 HTTP/1.1",
                &json!({ "items": [third], "nextCursor": null }),
            ),
        ],
        0,
        true,
        "",
    )
    .await;
    assert_eq!(
        serde_json::from_str::<Value>(&output).unwrap(),
        json!([first, second, third])
    );
}

#[tokio::test]
async fn ruling_list_prints_the_cursor_for_explicit_pages_and_follows_it_by_default() {
    let first = json!({
        "rulingId": ID, "tenantId": ID, "arbiterId": OTHER_ID, "caller": {"kind": "Person", "principalId": ID},
        "confidence": 0.9, "cost": {"costBasis": "NotReported"}, "createdAt": 2, "inputTokens": 1,
        "latencyMilliseconds": 5, "model": "jev-1.14.0", "outcome": {"kind": "Pending"}, "outputTokens": 1,
        "pick": "retry", "provider": "OpenRouter", "question": "Retry?"
    });
    let mut second = first.clone();
    second["rulingId"] = json!(THIRD_ID);
    second["createdAt"] = json!(1);
    let cursor = "2:opaque";
    let first_page = json!({"items": [first], "nextCursor": cursor});
    let last_page = json!({"items": [second], "nextCursor": null});

    let output = http(
        &["ruling", "list", "--limit", "1"],
        &[("GET /v1/rulings?limit=1 HTTP/1.1", &first_page)],
        0,
        false,
        "Next cursor 2:opaque\n",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap(), json!([first]));

    let output = http(
        &["ruling", "list", "--limit", "1", "--after", cursor],
        &[("GET /v1/rulings?after=2%3Aopaque&limit=1 HTTP/1.1", &last_page)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap(), json!([second]));

    let output = http(
        &["ruling", "list"],
        &[
            ("GET /v1/rulings HTTP/1.1", &first_page),
            ("GET /v1/rulings?after=2%3Aopaque HTTP/1.1", &last_page),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap(), json!([first, second]));
}

#[tokio::test]
async fn config_set_finds_a_secret_set_on_a_later_page() {
    let set = json!({
        "secretSetId": OTHER_ID, "tenantId": ID, "name": "target", "keys": [],
        "createdAt": 1, "updatedAt": 1
    });
    let renamed = json!({
        "secretSetId": OTHER_ID, "tenantId": ID, "name": "renamed", "keys": [],
        "createdAt": 1, "updatedAt": 1
    });
    let patch = format!("PATCH /v1/secret-sets/{OTHER_ID} HTTP/1.1 {{\"name\":\"renamed\"}}");
    let output = http(
        &["config", "set", "/secretSets/target/name", "\"renamed\""],
        &[
            (
                "GET /v1/secret-sets HTTP/1.1",
                &json!({ "items": [], "nextCursor": "page-2" }),
            ),
            (
                "GET /v1/secret-sets?after=page-2 HTTP/1.1",
                &json!({ "items": [set], "nextCursor": null }),
            ),
            (&patch, &renamed),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap(), renamed);
}

#[tokio::test]
async fn config_get_and_set_address_the_same_schedule_trigger_by_name() {
    let trigger = json!({
        "triggerId": ID, "tenantId": ID, "principalId": ID, "personaId": ID, "name": "nightly",
        "model": "test-model", "prompt": "Review yesterday", "createdAt": 1, "updatedAt": 1,
        "source": {"kind": "Schedule", "repository": "https://github.com/example/project",
                   "when": {"kind": "At", "at": "2026-12-10T07:00:00Z"},
                   "state": {"kind": "Paused", "pausedAt": "2026-12-09T18:00:00Z"},
                   "lastRun": {"kind": "Never"}}
    });
    let triggers = json!([trigger]);
    let read = http(
        &["config", "get", "/triggers/nightly/source/when/kind"],
        &[("GET /v1/triggers HTTP/1.1", &triggers)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&read).unwrap(), json!("At"));
    let mut summary = trigger.clone();
    summary.as_object_mut().unwrap().remove("prompt");
    let page = json!({"items": [summary], "nextCursor": null});
    let prompt = http(
        &["config", "get", "/triggers/nightly/prompt"],
        &[
            ("GET /v1/triggers HTTP/1.1", &page),
            (&format!("GET /v1/triggers/{ID} HTTP/1.1"), &trigger),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(
        serde_json::from_str::<Value>(&prompt).unwrap(),
        json!("Review yesterday")
    );
    let mut updated = trigger;
    updated["prompt"] = json!("Review today");
    let written = http(
        &["config", "set", "/triggers/nightly/prompt", "\"Review today\""],
        &[
            ("GET /v1/triggers HTTP/1.1", &page),
            (
                &format!(r#"PATCH /v1/triggers/{ID} HTTP/1.1 {{"prompt":"Review today"}}"#),
                &updated,
            ),
        ],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&written).unwrap(), updated);
}

#[tokio::test]
async fn session_lifecycle_get_and_set_print_the_timeouts_from_tenant_api_94() {
    let read = json!({"timeouts": {"idleSeconds": 60},
                      "resolved": {"idleSeconds": 60, "suspendedSeconds": 300, "stoppedSeconds": 300}});
    let stdout = http(
        &["session-lifecycle", "get"],
        &[("GET /v1/session-lifecycle HTTP/1.1", &read)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), read);
    let set = json!({"timeouts": {"idleSeconds": 60, "suspendedSeconds": 120, "stoppedSeconds": 180},
                     "resolved": {"idleSeconds": 60, "suspendedSeconds": 120, "stoppedSeconds": 180}});
    let stdout = http(
        &[
            "session-lifecycle",
            "set",
            "--idle-seconds",
            "60",
            "--suspended-seconds",
            "120",
            "--stopped-seconds",
            "180",
        ],
        &[(
            r#"PUT /v1/session-lifecycle HTTP/1.1 {"idleSeconds":60,"stoppedSeconds":180,"suspendedSeconds":120}"#,
            &set,
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), set);
    let defaults = json!({"timeouts": {},
                          "resolved": {"idleSeconds": 300, "suspendedSeconds": 300, "stoppedSeconds": 300}});
    let stdout = http(
        &["session-lifecycle", "set"],
        &[("PUT /v1/session-lifecycle HTTP/1.1 {}", &defaults)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), defaults);
}

fn not_found(method: &str) -> String {
    let problem = json!({"code": "NotFound", "title": "No such route",
                         "detail": format!("No route for {method} /v1/session-lifecycle"),
                         "fix": "Call /healthz or an operation of the tumpel contract in typespec"})
    .to_string();
    format!(
        "HTTP/1.1 404 Not Found\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{problem}",
        problem.len()
    )
}

#[tokio::test]
async fn session_lifecycle_get_and_set_print_the_refusal_of_tenant_api_93_plainly() {
    let (endpoint, served) = support::serve(vec![not_found("GET"), not_found("PUT")]).await;
    let directory = tempfile::tempdir().unwrap();
    let stdout = cli(
        &endpoint,
        directory.path(),
        &["session-lifecycle", "get"],
        1,
        false,
        "tumpel: No such route: No route for GET /v1/session-lifecycle. Call /healthz or an operation of the tumpel contract in typespec\n",
    )
    .await;
    assert_eq!(stdout, "");
    let stdout = cli(
        &endpoint,
        directory.path(),
        &["session-lifecycle", "set", "--idle-seconds", "60"],
        1,
        false,
        "tumpel: No such route: No route for PUT /v1/session-lifecycle. Call /healthz or an operation of the tumpel contract in typespec\n",
    )
    .await;
    assert_eq!(stdout, "");
    assert_eq!(
        served.await.unwrap(),
        [
            "GET /v1/session-lifecycle HTTP/1.1",
            r#"PUT /v1/session-lifecycle HTTP/1.1 {"idleSeconds":60}"#
        ]
    );
}

#[tokio::test]
async fn config_init_leaves_the_tenant_timeouts_out_on_tenant_api_93_and_reads_a_persona_with_a_field_it_does_not_know()
{
    let mut persona = persona_from_tenant_api_93();
    persona["pinnedNote"] = json!("added later");
    let personas = json!([persona]).to_string();
    let secret_sets =
        json!([{"secretSetId": ID, "tenantId": ID, "name": "github", "keys": [], "createdAt": 1, "updatedAt": 1}])
            .to_string();
    let ok = |body: &str| {
        format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
    };
    let (endpoint, served) = support::serve(vec![
        ok(&personas),
        ok(&secret_sets),
        ok("[]"),
        ok("[]"),
        ok("[]"),
        not_found("GET"),
    ])
    .await;
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("tumpel.json");
    cli(
        &endpoint,
        directory.path(),
        &["config", "init", file.to_str().unwrap()],
        0,
        false,
        &format!("wrote {}; export the environment variables its secret sets name, and put each persona file's bytes at the from path it names, before tumpel config apply\n", file.display()),
    )
    .await;
    assert_eq!(
        served.await.unwrap(),
        [
            "GET /v1/personas HTTP/1.1",
            "GET /v1/secret-sets HTTP/1.1",
            "GET /v1/hosts HTTP/1.1",
            "GET /v1/connectors HTTP/1.1",
            "GET /v1/triggers HTTP/1.1",
            "GET /v1/session-lifecycle HTTP/1.1"
        ]
    );
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written.get("sessionLifecycle"), None);
    assert_eq!(written["personas"][0]["name"], json!("foreman"));
    assert_eq!(written["personas"][0].get("sessionLifecycle"), None);
}

fn persona_from_tenant_api_93() -> Value {
    json!({"personaId": ID, "tenantId": ID, "name": "foreman", "harness": "Codex",
           "secretSetId": ID, "secretSetIds": [ID], "toolIds": [], "boxRetention": "Warm",
           "connectorIds": [], "files": [], "tumpelMcp": false, "createdAt": 1, "updatedAt": 1})
}

fn persona_from_tenant_api_94() -> Value {
    let mut persona = persona_from_tenant_api_93();
    persona["sessionLifecycle"] = json!({"idleSeconds": 30});
    persona["resolvedSessionLifecycle"] = json!({"idleSeconds": 30, "suspendedSeconds": 300, "stoppedSeconds": 300});
    persona
}

#[tokio::test]
async fn persona_get_prints_the_timeouts_from_tenant_api_94_and_their_absence_from_tenant_api_93() {
    for persona in [persona_from_tenant_api_93(), persona_from_tenant_api_94()] {
        let stdout = http(
            &["persona", "get", ID],
            &[(&format!("GET /v1/personas/{ID} HTTP/1.1"), &persona)],
            0,
            false,
            "",
        )
        .await;
        assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), persona);
    }
}

#[tokio::test]
async fn persona_create_update_and_patch_send_the_timeouts_and_refuse_a_write_tenant_api_93_drops_them() {
    let dropped = "tumpel: the control plane saved the persona without its timeouts because its version does not support them; ask its operator to update it, then set the timeouts again\n";
    for (persona, code, lines) in [
        (persona_from_tenant_api_93(), 1, dropped),
        (persona_from_tenant_api_94(), 0, ""),
    ] {
        let stdout = http(
            &[
                "persona",
                "create",
                "--name",
                "foreman",
                "--harness",
                "Codex",
                "--secret-set-id",
                ID,
                "--no-connectors",
                "--idle-seconds",
                "30",
                "--stopped-seconds",
                "600",
            ],
            &[(&format!(r#"POST /v1/personas HTTP/1.1 {{"connectorIds":[],"harness":"Codex","name":"foreman","secretSetId":"{ID}","sessionLifecycle":{{"idleSeconds":30,"stoppedSeconds":600}}}}"#), &persona)],
            code,
            false,
            lines,
        )
        .await;
        assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), persona);
        let stdout = http(
            &["persona", "update", ID, "--suspended-seconds", "120"],
            &[
                (&format!("GET /v1/personas/{ID} HTTP/1.1"), &persona),
                (&format!(r#"PUT /v1/personas/{ID} HTTP/1.1 {{"boxRetention":"Warm","connectorIds":[],"files":[],"name":"foreman","sessionLifecycle":{{"suspendedSeconds":120}},"tumpelMcp":false}}"#), &persona),
            ],
            code,
            false,
            lines,
        )
        .await;
        assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), persona);
        let stdout = http(
            &[
                "persona",
                "patch",
                ID,
                "--idle-seconds",
                "30",
                "--suspended-seconds",
                "120",
                "--stopped-seconds",
                "600",
            ],
            &[(
                &format!(r#"PATCH /v1/personas/{ID} HTTP/1.1 {{"sessionLifecycle":{{"idleSeconds":30,"stoppedSeconds":600,"suspendedSeconds":120}}}}"#),
                &persona,
            )],
            code,
            false,
            lines,
        )
        .await;
        assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), persona);
    }
}

#[tokio::test]
async fn turn_get_prints_an_evicted_turn_without_the_update_message() {
    let body = json!({"state": "Failed", "reason": "Evicted", "detail": "Host edge-1 had 120 MiB of memory free",
                      "failedAt": "2026-12-21T00:00:00Z", "turnId": ID, "sessionId": ID, "tenantId": ID,
                      "boxId": ID, "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1});
    let stdout = http(
        &["turn", "get", ID],
        &[(&format!("GET /v1/turns/{ID} HTTP/1.1"), &body)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
}

#[tokio::test]
async fn config_init_writes_the_timeouts_each_persona_sets_on_tenant_api_94() {
    let personas = json!([persona_from_tenant_api_94()]);
    let secret_sets =
        json!([{"secretSetId": ID, "tenantId": ID, "name": "github", "keys": [], "createdAt": 1, "updatedAt": 1}]);
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("tumpel.json");
    http(
        &["config", "init", file.to_str().unwrap()],
        &[
            ("GET /v1/personas HTTP/1.1", &personas),
            ("GET /v1/secret-sets HTTP/1.1", &secret_sets),
            ("GET /v1/hosts HTTP/1.1", &json!([])),
            ("GET /v1/connectors HTTP/1.1", &json!([])),
            ("GET /v1/triggers HTTP/1.1", &json!([])),
            (
                "GET /v1/session-lifecycle HTTP/1.1",
                &json!({"timeouts": {}, "resolved": {"idleSeconds": 300, "suspendedSeconds": 300, "stoppedSeconds": 300}}),
            ),
        ],
        0,
        false,
        &format!("wrote {}; export the environment variables its secret sets name, and put each persona file's bytes at the from path it names, before tumpel config apply\n", file.display()),
    )
    .await;
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["sessionLifecycle"], json!({}));
    assert_eq!(written["personas"][0]["sessionLifecycle"], json!({"idleSeconds": 30}));
}

#[tokio::test]
async fn persona_update_reads_a_tenant_api_93_persona_with_a_field_it_does_not_know() {
    let mut persona = persona_from_tenant_api_93();
    persona["pinnedNote"] = json!("added later");
    http(
        &["persona", "update", ID, "--name", "lead"],
        &[
            (&format!("GET /v1/personas/{ID} HTTP/1.1"), &persona),
            (&format!(r#"PUT /v1/personas/{ID} HTTP/1.1 {{"boxRetention":"Warm","connectorIds":[],"files":[],"name":"lead","tumpelMcp":false}}"#), &persona),
        ],
        0,
        false,
        "",
    )
    .await;
}

#[tokio::test]
async fn persona_get_prints_a_persona_with_an_unreadable_resolved_lifecycle_with_the_update_message() {
    let mut persona = persona_from_tenant_api_94();
    persona["resolvedSessionLifecycle"] = json!({"idleSeconds": "soon"});
    let stdout = http(
        &["persona", "get", ID],
        &[(&format!("GET /v1/personas/{ID} HTTP/1.1"), &persona)],
        0,
        true,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), persona);
}

const REPOSITORY: &str = "https%3A%2F%2Fgithub.com%2Fexample%2Fproject";

#[tokio::test]
async fn prebuild_configuration_create_list_get_update_and_set_status_speak_the_task_6_schema() {
    let pending = json!({
        "prebuildConfigurationId": ID, "repository": "https://github.com/example/project", "branch": "main",
        "secretSetIds": [OTHER_ID], "automaticBuilds": true, "rebuildOnBaseImageChange": false,
        "status": {"state": "Pending", "prebuildId": null},
        "principalId": ID, "onboardedAt": "2026-12-22T00:00:00Z", "createdAt": 1, "updatedAt": 1
    });
    let stdout = http(
        &[
            "prebuild-configuration",
            "create",
            "--repository",
            "https://github.com/example/project",
            "--branch",
            "main",
            "--secret-set-id",
            OTHER_ID,
            "--automatic-builds",
        ],
        &[(
            &format!(
                r#"POST /v1/prebuild-configurations HTTP/1.1 {{"automaticBuilds":true,"branch":"main","rebuildOnBaseImageChange":false,"repository":"https://github.com/example/project","secretSetIds":["{OTHER_ID}"]}}"#
            ),
            &pending,
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), pending);
    let mut failing = pending.clone();
    failing["status"] = json!({
        "state": "Failing", "reason": "BuildFailed", "detail": "npm ci exited with code 1",
        "failedKey": {"inputDigest": "a".repeat(64), "guestImageDigest": "b".repeat(64)}, "failedBuilds": 2
    });
    let stdout = http(
        &[
            "prebuild-configuration",
            "list",
            "--repository",
            "https://github.com/example/project",
        ],
        &[(
            &format!("GET /v1/prebuild-configurations?repository={REPOSITORY} HTTP/1.1"),
            &json!({"items": [failing], "nextCursor": null}),
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), json!([failing]));
    let stdout = http(
        &["prebuild-configuration", "get", ID],
        &[(&format!("GET /v1/prebuild-configurations/{ID} HTTP/1.1"), &failing)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), failing);
    let mut updated = failing.clone();
    updated["secretSetIds"] = json!([]);
    updated["rebuildOnBaseImageChange"] = json!(true);
    let stdout = http(
        &[
            "prebuild-configuration",
            "update",
            ID,
            "--no-secret-sets",
            "--rebuild-on-base-image-change",
            "true",
        ],
        &[(
            &format!(
                r#"PATCH /v1/prebuild-configurations/{ID} HTTP/1.1 {{"rebuildOnBaseImageChange":true,"secretSetIds":[]}}"#
            ),
            &updated,
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), updated);
    let mut active = updated.clone();
    active["status"] = json!({"state": "Active", "prebuildId": THIRD_ID});
    let stdout = http(
        &["prebuild-configuration", "set-status", ID, "--status", "Active"],
        &[(
            &format!(r#"PUT /v1/prebuild-configurations/{ID}/status HTTP/1.1 {{"status":"Active"}}"#),
            &active,
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), active);
}

#[tokio::test]
async fn prebuild_configuration_delete_reports_the_offboarded_configuration() {
    let (endpoint, served) =
        support::serve(vec!["HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n".to_string()]).await;
    let directory = tempfile::tempdir().unwrap();
    let stdout = cli(
        &endpoint,
        directory.path(),
        &["prebuild-configuration", "delete", ID],
        0,
        false,
        &format!("deleted prebuild configuration {ID}\n"),
    )
    .await;
    assert_eq!(stdout, "");
    assert_eq!(
        served.await.unwrap(),
        [format!("DELETE /v1/prebuild-configurations/{ID} HTTP/1.1")]
    );
}

#[tokio::test]
async fn prebuild_settings_get_and_set_speak_the_task_6_schema() {
    let defaults = json!({"failureLimit": 10, "keptBaseImages": 3, "maxSecretSets": 100});
    let stdout = http(
        &["prebuild-settings", "get"],
        &[("GET /v1/prebuild-settings HTTP/1.1", &defaults)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), defaults);
    let changed = json!({"failureLimit": 2, "keptBaseImages": 3, "maxSecretSets": 0});
    let stdout = http(
        &[
            "prebuild-settings",
            "set",
            "--failure-limit",
            "2",
            "--max-secret-sets",
            "0",
        ],
        &[(
            r#"PATCH /v1/prebuild-settings HTTP/1.1 {"failureLimit":2,"maxSecretSets":0}"#,
            &changed,
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), changed);
}

#[tokio::test]
async fn prebuild_list_get_failure_and_preview_speak_the_task_6_schema() {
    let prebuild = json!({
        "prebuildId": THIRD_ID, "tenantId": ID, "prebuildConfigurationId": ID,
        "repository": "https://github.com/example/project", "branch": "main", "headSha": "c".repeat(40),
        "key": {"inputDigest": "a".repeat(64), "guestImageDigest": "b".repeat(64)},
        "status": {"state": "Done", "layerDigest": "d".repeat(64), "layerSizeBytes": 1024,
                   "finishedAt": "2026-12-22T00:10:00Z"},
        "startedBy": {"kind": "Onboarding", "principalId": ID}, "startedAt": "2026-12-22T00:00:00Z",
        "logUrl": "https://example.com/log", "createdAt": 1, "updatedAt": 2
    });
    let stdout = http(
        &[
            "prebuild",
            "list",
            "--repository",
            "https://github.com/example/project",
            "--state",
            "Done",
        ],
        &[(
            &format!("GET /v1/prebuilds?repository={REPOSITORY}&state=Done HTTP/1.1"),
            &json!({"items": [prebuild], "nextCursor": null}),
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), json!([prebuild]));
    let stdout = http(
        &["prebuild", "get", THIRD_ID],
        &[(&format!("GET /v1/prebuilds/{THIRD_ID} HTTP/1.1"), &prebuild)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), prebuild);
    let failure = json!({"prebuildId": THIRD_ID, "tenantId": ID, "phase": "Build",
                         "detail": "npm ci exited with code 1", "fix": "Fix the lockfile", "createdAt": 3});
    let stdout = http(
        &["prebuild", "failure", THIRD_ID],
        &[(&format!("GET /v1/prebuilds/{THIRD_ID}/failure HTTP/1.1"), &failure)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), failure);
    let preview = json!({
        "repository": "https://github.com/example/project", "configSource": "RepositoryFile", "commands": [],
        "containerEnv": {}, "branch": "release", "inputDigest": "a".repeat(64), "findings": [],
        "keyFiles": ["package-lock.json"]
    });
    let stdout = http(
        &[
            "prebuild",
            "preview",
            "--repository",
            "https://github.com/example/project",
            "--branch",
            "release",
        ],
        &[(
            r#"POST /v1/prebuilds/preview HTTP/1.1 {"branch":"release","repository":"https://github.com/example/project","source":"RepositoryFile"}"#,
            &preview,
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), preview);
}

#[tokio::test]
async fn prebuild_template_list_get_and_open_pull_request_speak_the_task_6_schema() {
    let stdout = http(
        &["prebuild-template", "list"],
        &[(
            "GET /v1/prebuild-templates HTTP/1.1",
            &json!({"items": [], "nextCursor": null}),
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), json!([]));
    let version = json!({
        "prebuildTemplateId": "npm", "prebuildTemplateVersion": 1, "summary": "Node with npm",
        "installs": [], "toolchains": [], "digest": "e".repeat(64), "devcontainer": "{}"
    });
    let stdout = http(
        &["prebuild-template", "get", "--template", "npm", "--version", "1"],
        &[("GET /v1/prebuild-templates/npm/versions/1 HTTP/1.1", &version)],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), version);
    let pull_request = json!({
        "repository": "https://github.com/example/project", "branch": "tumpel/prebuild-setup-0123456789abcdef",
        "baseBranch": "release", "pullRequestNumber": 7, "url": "https://github.com/example/project/pull/7",
        "state": "Open"
    });
    let stdout = http(
        &[
            "prebuild-template",
            "open-pull-request",
            "--repository",
            "https://github.com/example/project",
            "--template",
            "npm",
            "--version",
            "1",
            "--branch",
            "release",
        ],
        &[(
            r#"POST /v1/prebuild-templates/pull-request HTTP/1.1 {"branch":"release","prebuildTemplateId":"npm","prebuildTemplateVersion":1,"replace":false,"repository":"https://github.com/example/project"}"#,
            &pull_request,
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), pull_request);
}

#[tokio::test]
async fn session_start_and_start_from_issue_send_a_model_and_no_prebuild_only_when_asked() {
    let turn = json!({"state": "Offered", "turnId": ID, "sessionId": ID, "tenantId": ID,
                      "boxId": ID, "prompt": "Review", "lineCount": 0, "createdAt": 1, "updatedAt": 1});
    let mut started = json!({
        "session": {
            "state": "Queued", "sessionId": ID, "tenantId": ID, "principalId": ID,
            "personaId": ID, "harness": "Codex", "harnessVersion": "1.0",
            "model": "test-model", "origin": {"kind": "Prompt"}, "tags": [],
            "startedBy": {"kind": "Person", "principalId": ID},
            "repository": "https://github.com/example/project", "boxRetention": "Warm", "boxMemoryMib": 4096,
            "lastTurnId": ID, "lastTurnAt": "2026-12-22T00:00:00Z", "lastTurnState": "Offered",
            "lastTurn": turn, "createdAt": 1, "updatedAt": 1
        },
        "turn": turn
    });
    let stdout = http(
        &[
            "session",
            "start",
            "--repository",
            "https://github.com/example/project",
            "--model",
            "test-model",
            "--persona-id",
            ID,
            "--prompt",
            "Review",
            "--no-prebuild",
        ],
        &[(
            &format!(
                r#"POST /v1/sessions HTTP/1.1 {{"model":"test-model","noPrebuild":true,"personaId":"{ID}","prompt":"Review","repository":"https://github.com/example/project"}}"#
            ),
            &started,
        )],
        0,
        false,
        &format!("{ID}\n"),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), started);
    let mut from_issue = started.clone();
    from_issue["issue"] = json!({"sessionId": ID, "issueNumber": 7, "title": "Fix the build",
                                 "htmlUrl": "https://github.com/example/project/issues/7",
                                 "branch": "ticket/7-fix-the-build"});
    from_issue["session"]["origin"] = json!({"kind": "Issue", "issueNumber": 7, "title": "Fix the build",
                                             "htmlUrl": "https://github.com/example/project/issues/7",
                                             "branch": "ticket/7-fix-the-build"});
    let stdout = http(
        &[
            "session",
            "start-from-issue",
            "--owner",
            "example",
            "--name",
            "project",
            "--issue-number",
            "7",
            "--model",
            "test-model",
            "--persona-id",
            ID,
            "--no-prebuild",
        ],
        &[(
            &format!(
                r#"POST /v1/sessions/from-issue HTTP/1.1 {{"issueNumber":7,"model":"test-model","name":"project","noPrebuild":true,"owner":"example","personaId":"{ID}"}}"#
            ),
            &from_issue,
        )],
        0,
        false,
        &format!("{ID}\n"),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), from_issue);
    started["session"].as_object_mut().unwrap().remove("model");
    let stdout = http(
        &[
            "session",
            "start",
            "--repository",
            "https://github.com/example/project",
            "--persona-id",
            ID,
            "--prompt",
            "Review",
        ],
        &[(
            &format!(
                r#"POST /v1/sessions HTTP/1.1 {{"personaId":"{ID}","prompt":"Review","repository":"https://github.com/example/project"}}"#
            ),
            &started,
        )],
        0,
        false,
        &format!("{ID}\n"),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), started);
}

#[tokio::test]
async fn session_start_and_start_from_issue_send_the_box_memory() {
    let mut session = named_session();
    session["boxMemoryMib"] = json!(2048);
    let started = json!({"session": session, "turn": session["lastTurn"]});
    let stdout = http(
        &[
            "session",
            "start",
            "--repository",
            "https://github.com/example/project",
            "--persona-id",
            ID,
            "--prompt",
            "Review",
            "--box-memory-mib",
            "2048",
        ],
        &[(
            &format!(
                r#"POST /v1/sessions HTTP/1.1 {{"boxMemoryMib":2048,"personaId":"{ID}","prompt":"Review","repository":"https://github.com/example/project"}}"#
            ),
            &started,
        )],
        0,
        false,
        &format!("wise owl ({OTHER_ID})\n"),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), started);
    let mut from_issue = started;
    from_issue["issue"] = json!({"sessionId": OTHER_ID, "issueNumber": 7, "title": "Fix the build",
                                 "htmlUrl": "https://github.com/example/project/issues/7",
                                 "branch": "ticket/7-fix-the-build"});
    let stdout = http(
        &[
            "session",
            "start-from-issue",
            "--owner",
            "example",
            "--name",
            "project",
            "--issue-number",
            "7",
            "--persona-id",
            ID,
            "--box-memory-mib",
            "2048",
        ],
        &[(
            &format!(
                r#"POST /v1/sessions/from-issue HTTP/1.1 {{"boxMemoryMib":2048,"issueNumber":7,"name":"project","owner":"example","personaId":"{ID}"}}"#
            ),
            &from_issue,
        )],
        0,
        false,
        &format!("wise owl ({OTHER_ID})\n"),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), from_issue);
}

#[tokio::test]
async fn session_patch_sends_the_box_memory_and_prints_the_session_with_it() {
    let mut changed = named_session();
    changed["boxMemoryMib"] = json!(6144);
    let stdout = http(
        &["session", "patch", "wise owl", "--box-memory-mib", "6144"],
        &[(
            r#"PATCH /v1/sessions/wise%20owl HTTP/1.1 {"boxMemoryMib":6144}"#,
            &changed,
        )],
        0,
        false,
        &format!("wise owl ({OTHER_ID})\n"),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), changed);
}

#[tokio::test]
async fn metrics_turns_sends_the_order() {
    let page = json!({"points": [], "cursor": "next", "finished": true});
    let stdout = http(
        &[
            "metrics",
            "turns",
            "turn.memory.used",
            "--from",
            "2026-12-23T00:00:00+01:00",
            "--to",
            "2026-12-24T00:00:00+01:00",
            "--order",
            "ValueDescending",
        ],
        &[(
            "GET /v1/metrics/turn.memory.used/turns?from=2026-12-23T00%3A00%3A00%2B01%3A00&order=ValueDescending&to=2026-12-24T00%3A00%3A00%2B01%3A00 HTTP/1.1",
            &page,
        )],
        0,
        false,
        "",
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), page);
}

#[tokio::test]
async fn session_start_prints_the_detail_and_fix_of_a_prebuild_failing_refusal() {
    let problem = json!({"code": "PrebuildFailing", "title": "Prebuild failing",
                         "detail": "The prebuild of https://github.com/example/project failed: npm ci exited with code 1",
                         "fix": "Fix the build and set the configuration Active, or start with noPrebuild"});
    let response = format!(
        "HTTP/1.1 409 Conflict\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{problem}",
        problem.to_string().len()
    );
    let (endpoint, served) = support::serve(vec![response]).await;
    let directory = tempfile::tempdir().unwrap();
    let stdout = cli(
        &endpoint,
        directory.path(),
        &[
            "session",
            "start",
            "--repository",
            "https://github.com/example/project",
            "--model",
            "test-model",
            "--persona-id",
            ID,
            "--prompt",
            "Review",
        ],
        1,
        false,
        "tumpel: Prebuild failing: The prebuild of https://github.com/example/project failed: npm ci exited with code 1. Fix the build and set the configuration Active, or start with noPrebuild\n",
    )
    .await;
    assert_eq!(stdout, "");
    assert_eq!(served.await.unwrap().len(), 1);
}

#[tokio::test]
async fn session_get_prints_a_prebuild_hit_miss_and_none_without_the_update_message() {
    for layer in [
        json!({"layer": "Hit", "prebuildId": THIRD_ID, "layerDigest": "d".repeat(64)}),
        json!({"layer": "Miss", "prebuildId": THIRD_ID, "layerDigest": "d".repeat(64), "inputDigest": "a".repeat(64)}),
        json!({"layer": "None", "reason": "NoPrebuildRequested", "detail": "The session was started without a prebuild"}),
    ] {
        let mut session = named_session();
        session["prebuildLayer"] = layer;
        let stdout = http(
            &["session", "get", OTHER_ID],
            &[(&format!("GET /v1/sessions/{OTHER_ID} HTTP/1.1"), &session)],
            0,
            false,
            &format!("wise owl ({OTHER_ID})\n"),
        )
        .await;
        assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), session);
    }
}

fn answer(body: &Value) -> String {
    let body = body.to_string();
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[tokio::test]
async fn limits_get_prints_who_passed_a_soft_limit_and_the_older_shape_without_the_update_message() {
    let rate = json!({"soft": {"perMinute": 20, "burst": 50}, "hard": {"perMinute": 200, "burst": 200}});
    let budget = json!({"measure": "RowsWritten", "window": "Hour", "soft": 50_000, "hard": 3_300_000});
    let profile = json!({"writesPerMinute": 200, "hostFramesPerMinute": 200,
                         "usage": [{"measure": "RowsWritten", "window": "Hour", "limit": 3_300_000}]});
    let current = json!({
        "source": "Custom", "profile": profile,
        "limits": {"writes": rate, "reads": rate, "webhookDeliveries": rate, "hostFrames": rate, "usage": [budget]},
        "own": {"writes": rate},
        "signals": [
            {"event": "SoftLimitPassed", "eventId": 8, "tenantId": ID, "createdAt": 1_798_034_000_000_i64,
             "sessionId": OTHER_ID, "limit": "Writes", "scope": "Client", "softPerMinute": 20, "softBurst": 50,
             "used": 51, "since": 1_798_033_990_000_i64,
             "most": {"client": {"kind": "Session", "sessionId": OTHER_ID}, "used": 51,
                      "calls": [{"call": "PATCH /v1/personas/{personaId}", "used": 51}]}},
            {"event": "UsageNearLimit", "eventId": 7, "tenantId": ID, "createdAt": 1_798_033_000_000_i64, "tier": "Configured",
             "measure": "RowsWritten", "window": "Hour", "used": 50_001, "limit": 3_300_000, "soft": 50_000,
             "resetsAt": "2026-12-23T15:00:00Z"}
        ]
    });
    let mut with_wake_triggers = current.clone();
    with_wake_triggers["limits"]["wakeTriggersPerSession"] = json!({"soft": 12, "hard": 20});
    with_wake_triggers["limits"]["wakeTriggersPerTenant"] = json!({"soft": 60, "hard": 100});
    with_wake_triggers["own"] = json!({"wakeTriggersPerTenant": {"soft": 60, "hard": 100}});
    with_wake_triggers["signals"] = json!([
        {"event": "WakeTriggersNearLimit", "eventId": 9, "tenantId": ID, "createdAt": 1_798_035_000_000_i64,
         "sessionId": OTHER_ID, "scope": "Tenant", "used": 61, "soft": 60, "hard": 100,
         "holders": [{"sessionId": OTHER_ID, "used": 11}, {"sessionId": ID, "used": 9}]}
    ]);
    let quiet = json!({"source": "Configured", "profile": profile, "signals": []});
    let older = json!({"source": "Configured", "profile": profile});
    for body in [current, with_wake_triggers, quiet, older] {
        let stdout = http(&["limits", "get"], &[("GET /v1/limits HTTP/1.1", &body)], 0, false, "").await;
        assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), body);
    }
}

#[tokio::test]
async fn limits_set_sends_only_the_limits_a_file_names_and_keeps_an_empty_usage_list() {
    let answered =
        json!({"source": "Custom", "profile": {"writesPerMinute": 40, "hostFramesPerMinute": 600, "usage": []}});
    for (file, sent) in [
        (
            r#"{"writes":{"soft":{"perMinute":20,"burst":50},"hard":{"perMinute":40,"burst":90}}}"#,
            r#"{"writes":{"hard":{"burst":90,"perMinute":40},"soft":{"burst":50,"perMinute":20}}}"#,
        ),
        (r#"{"usage":[]}"#, r#"{"usage":[]}"#),
        (
            r#"{"wakeTriggersPerSession":{"soft":12,"hard":20}}"#,
            r#"{"wakeTriggersPerSession":{"hard":20,"soft":12}}"#,
        ),
    ] {
        let (endpoint, served) = support::serve(vec![answer(&answered)]).await;
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("limits.json"), file).unwrap();
        let args = ["limits", "set", "--file", "limits.json"];
        let stdout = cli(&endpoint, directory.path(), &args, 0, false, "").await;
        assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), answered);
        assert_eq!(served.await.unwrap(), [format!("PUT /v1/limits HTTP/1.1 {sent}")]);
    }
}

#[tokio::test]
async fn deployment_limits_set_sends_only_the_named_limits_and_prints_the_stored_ones() {
    let rate = json!({"soft": {"perMinute": 50, "burst": 100}, "hard": {"perMinute": 600, "burst": 1200}});
    let limits = json!({"writes": rate, "reads": rate, "webhookDeliveries": rate, "hostFrames": rate, "usage": []});
    let mut ceiling = limits.clone();
    ceiling["wakeTriggersPerTenant"] = json!({"soft": 170, "hard": 290});
    let stored = json!({"defaultTier": "Configured", "free": limits, "configured": limits, "ceiling": ceiling});
    let (endpoint, served) = support::serve(vec![answer(&stored)]).await;
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("limits.json"),
        r#"{"configured":{"reads":{"soft":{"perMinute":50,"burst":100},"hard":{"perMinute":600,"burst":1200}}},"ceiling":{"usage":[],"wakeTriggersPerTenant":{"soft":170,"hard":290}}}"#,
    )
    .unwrap();
    let args = ["deployment-limits", "set", "--file", "limits.json"];
    let stdout = cli(&endpoint, directory.path(), &args, 0, false, "").await;
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), stored);
    assert_eq!(
        served.await.unwrap(),
        [
            r#"PATCH /v1/deployment-limits HTTP/1.1 {"ceiling":{"usage":[],"wakeTriggersPerTenant":{"hard":290,"soft":170}},"configured":{"reads":{"hard":{"burst":1200,"perMinute":600},"soft":{"burst":100,"perMinute":50}}}}"#
        ]
    );
}
