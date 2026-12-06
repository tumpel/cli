mod support;

use serde_json::json;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const HOST: &str = "00000000-0000-4000-8000-000000000007";

#[tokio::test]
async fn host_remove_deletes_the_host_once_confirmed() {
    let (endpoint, served) =
        support::serve(vec!["HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n".to_string()]).await;
    let directory = tempfile::tempdir().unwrap();
    let credentials = directory.path().join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_tumpel"))
        .env_clear()
        .env("TUMPEL_ENDPOINT", &endpoint)
        .env("TUMPEL_ENV_FILE", credentials)
        .current_dir(directory.path())
        .args(["host", "remove", HOST])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"y\n").await.unwrap();
    let output = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .expect("CLI scenario timed out")
        .unwrap();
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("Remove host {HOST}? It is revoked, then deleted with its tokens, usage and labels. [y/N] removed host {HOST}\n")
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"");
    assert_eq!(served.await.unwrap(), [format!("DELETE /v1/hosts/{HOST} HTTP/1.1")]);
}

#[tokio::test]
async fn host_remove_sends_nothing_when_declined() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let directory = tempfile::tempdir().unwrap();
    let credentials = directory.path().join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_tumpel"))
        .env_clear()
        .env("TUMPEL_ENDPOINT", &endpoint)
        .env("TUMPEL_ENV_FILE", credentials)
        .current_dir(directory.path())
        .args(["host", "remove", HOST])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"n\n").await.unwrap();
    let output = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .expect("CLI scenario timed out")
        .unwrap();
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("Remove host {HOST}? It is revoked, then deleted with its tokens, usage and labels. [y/N] tumpel: host {HOST} was not removed; answer y to remove it\n")
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    listener.set_nonblocking(true).unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

#[tokio::test]
async fn host_remove_sends_nothing_when_stdin_closes_before_the_newline() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let directory = tempfile::tempdir().unwrap();
    let credentials = directory.path().join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_tumpel"))
        .env_clear()
        .env("TUMPEL_ENDPOINT", &endpoint)
        .env("TUMPEL_ENV_FILE", credentials)
        .current_dir(directory.path())
        .args(["host", "remove", HOST])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"y").await.unwrap();
    let output = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .expect("CLI scenario timed out")
        .unwrap();
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("Remove host {HOST}? It is revoked, then deleted with its tokens, usage and labels. [y/N] tumpel: host {HOST} was not removed; answer y to remove it\n")
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    listener.set_nonblocking(true).unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

#[tokio::test]
async fn host_remove_prints_the_problem_for_an_unknown_host() {
    let problem = json!({"code": "NotFound", "title": "Not found",
                         "detail": "No host with this id exists in the tenant",
                         "fix": "Pass a hostId that tumpel host list prints"});
    let response = format!(
        "HTTP/1.1 404 Not Found\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{problem}",
        problem.to_string().len()
    );
    let (endpoint, served) = support::serve(vec![response]).await;
    let directory = tempfile::tempdir().unwrap();
    let credentials = directory.path().join("env");
    std::fs::write(&credentials, "TUMPEL_TOKEN=scenario-credential\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_tumpel"))
        .env_clear()
        .env("TUMPEL_ENDPOINT", &endpoint)
        .env("TUMPEL_ENV_FILE", credentials)
        .current_dir(directory.path())
        .args(["host", "remove", HOST])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"y\n").await.unwrap();
    let output = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .expect("CLI scenario timed out")
        .unwrap();
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("Remove host {HOST}? It is revoked, then deleted with its tokens, usage and labels. [y/N] tumpel: Not found: No host with this id exists in the tenant. Pass a hostId that tumpel host list prints\n")
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    assert_eq!(served.await.unwrap(), [format!("DELETE /v1/hosts/{HOST} HTTP/1.1")]);
}
