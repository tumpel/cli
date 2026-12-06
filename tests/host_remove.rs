mod support;

use std::time::Duration;
use tokio::process::Command;

#[tokio::test]
async fn host_remove_deletes_the_host_and_says_so() {
    let host = "00000000-0000-4000-8000-000000000007";
    let (endpoint, served) =
        support::serve(vec!["HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n".to_string()]).await;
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
            .args(["host", "remove", host])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("CLI scenario timed out")
    .unwrap();
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("removed host {host}\n")
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"");
    assert_eq!(served.await.unwrap(), [format!("DELETE /v1/hosts/{host} HTTP/1.1")]);
}
