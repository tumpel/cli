mod support;

use serde_json::json;
use std::time::Duration;
use tokio::process::Command;

const TENANT: &str = "00000000-0000-4000-8000-000000000000";
const SECRET_SET: &str = "00000000-0000-4000-8000-000000000003";
const SIGN_IN: &str = "00000000-0000-4000-8000-000000000004";

#[tokio::test]
async fn mistral_sign_in_starts_a_sign_in_for_the_secret_set_and_prints_the_link() {
    let sign_in = json!({
        "mistralSignInId": SIGN_IN, "tenantId": TENANT, "principalId": TENANT, "secretSetId": SECRET_SET,
        "status": {"state": "AwaitingSignIn", "signInUrl": "https://console.mistral.ai/vibe/sign-in/abc",
                   "expiresAt": "2026-12-07T12:10:00+00:00"},
        "createdAt": 1, "updatedAt": 1
    });
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{sign_in}",
        sign_in.to_string().len()
    );
    let (endpoint, served) = support::serve(vec![response]).await;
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
            .args(["mistral", "sign-in", "--secret-set-id", SECRET_SET])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(
        served.await.unwrap(),
        [format!(
            r#"POST /v1/mistral-connection/sign-in HTTP/1.1 {{"secretSetId":"{SECRET_SET}"}}"#
        )]
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "open signInUrl in a browser and approve the sign-in on Mistral before expiresAt, then run tumpel mistral get-sign-in with the mistralSignInId; the key goes into the secret set as MISTRAL_API_KEY and is never shown\n"
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        sign_in
    );
}

#[tokio::test]
async fn mistral_get_sign_in_reads_the_sign_in_and_prints_why_it_failed() {
    let sign_in = json!({
        "mistralSignInId": SIGN_IN, "tenantId": TENANT, "principalId": TENANT, "secretSetId": SECRET_SET,
        "status": {"state": "Failed", "reason": "Denied",
                   "detail": "The sign-in was denied on the Mistral page. Start a new sign-in and approve it.",
                   "failedAt": "2026-12-07T12:05:00+00:00"},
        "createdAt": 1, "updatedAt": 2
    });
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{sign_in}",
        sign_in.to_string().len()
    );
    let (endpoint, served) = support::serve(vec![response]).await;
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
            .args(["mistral", "get-sign-in", SIGN_IN])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(
        served.await.unwrap(),
        [format!("GET /v1/mistral-connection/sign-ins/{SIGN_IN} HTTP/1.1")]
    );
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        sign_in
    );
}
