use crate::api::types::{
    EntityId, EventFrame, Sequence, TenantEventType, TranscriptFollow, TranscriptFollowPair, TranscriptFollowType,
    TranscriptPage,
};
use crate::api::{types::TenantEvent, Client, ContainsUnrecognised};
use crate::sessions::resolve_session;
use crate::{print_json, shown, signed_in, EventsCommand};
use anyhow::{bail, Context, Result};
use futures_util::{SinkExt, StreamExt};
use std::future::Future;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{Error as WsError, Message, Utf8Bytes};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const OPEN_LIMIT: Duration = Duration::from_secs(10);
pub(crate) const RECONNECT_AFTER: Duration = Duration::from_secs(1);

type EventSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub async fn events(command: EventsCommand) -> Result<()> {
    match command {
        EventsCommand::Wait {
            after_event_id,
            event,
            session_id,
            turn_id,
            timeout_seconds,
        } => wait(after_event_id, event, session_id, turn_id, timeout_seconds).await,
        EventsCommand::Follow {
            after_event_id,
            event,
            session_id,
        } => follow(after_event_id, &event, session_id).await,
    }
}

async fn resolved_sessions(client: &Client, endpoint: &str, session_ids: Vec<String>) -> Result<Vec<EntityId>> {
    let mut resolved = Vec::new();
    for session in session_ids {
        resolved.push(resolve_session(client, endpoint, "--session-id", &session).await?);
    }
    Ok(resolved)
}

fn server_session(session_ids: &[EntityId]) -> Option<&EntityId> {
    match session_ids {
        [session] => Some(session),
        _ => None,
    }
}

fn names_session(event: &serde_json::Value, session_ids: &[EntityId]) -> bool {
    session_ids.is_empty()
        || event
            .get("sessionId")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|session| session_ids.iter().any(|wanted| wanted.as_str() == session))
}

fn names_turn(event: &serde_json::Value, turn_id: Option<&str>) -> bool {
    turn_id.is_none_or(|turn| event.get("turnId").and_then(serde_json::Value::as_str) == Some(turn))
}

async fn wait(
    after_event_id: Option<i64>,
    event: Vec<TenantEventType>,
    session_id: Vec<String>,
    turn_id: Option<String>,
    timeout_seconds: u64,
) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    let session_id = resolved_sessions(&client, &endpoint, session_id).await?;
    let session = server_session(&session_id);
    let types = (!event.is_empty()).then_some(event);
    let deadline = Instant::now() + Duration::from_secs(timeout_seconds);
    let after = after_event_id.map(Sequence);
    let page = shown(
        client
            .events_list(after.as_ref(), types.as_ref(), session, None, None)
            .await,
        || format!("{endpoint}/v1/events"),
    )?;
    let happened = page
        .get("events")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .find(|event| names_session(event, &session_id) && names_turn(event, turn_id.as_deref()));
    if let Some(found) = happened {
        return print_json(found);
    }
    let cursor = page
        .get("lastEventId")
        .and_then(serde_json::Value::as_i64)
        .ok_or_else(|| crate::unrecognised_response(&endpoint))?;
    let first_match = stream(
        &endpoint,
        &credentials.token,
        Some(cursor),
        types.as_deref().unwrap_or_default(),
        &session_id,
        |_, event| {
            let matches = names_turn(event, turn_id.as_deref());
            if matches {
                print_json(event)?;
            }
            Ok(matches)
        },
    );
    match tokio::time::timeout_at(deadline, first_match).await {
        Ok(outcome) => outcome,
        Err(_) => {
            bail!("No matching event happened within {timeout_seconds} seconds. Run the command again to keep waiting.")
        }
    }
}

fn follow_url(
    endpoint: &str,
    after_event_id: Option<i64>,
    event: &[TenantEventType],
    session_id: Option<&str>,
) -> Result<String> {
    let mut url = reqwest::Url::parse(&format!("{endpoint}/v1/events"))
        .context("the stored endpoint is not a URL; run tumpel login")?;
    let scheme = if url.scheme() == "http" { "ws" } else { "wss" };
    url.set_scheme(scheme)
        .map_err(|()| anyhow::anyhow!("the stored endpoint {endpoint} cannot carry a WebSocket; run tumpel login"))?;
    {
        let mut query = url.query_pairs_mut();
        if let Some(after) = after_event_id {
            query.append_pair("afterEventId", &after.to_string());
        }
        for kind in event {
            query.append_pair("event", &kind.to_string());
        }
        if let Some(session) = session_id {
            query.append_pair("sessionId", session);
        }
    }
    Ok(url.into())
}

async fn connect(url: String, token: &str) -> Result<EventSocket> {
    let mut request = url.into_client_request()?;
    let mut authorization = HeaderValue::from_str(&format!("Bearer {token}"))
        .context("the stored token is not a valid header value; run tumpel login")?;
    authorization.set_sensitive(true);
    request.headers_mut().insert("authorization", authorization);
    match Box::pin(tokio_tungstenite::connect_async(request)).await {
        Ok((socket, _)) => Ok(socket),
        Err(WsError::Http(response)) => bail!(
            "The Tumpel service refused to stream events with status {}: {}",
            response.status().as_u16(),
            String::from_utf8_lossy(response.body().as_deref().unwrap_or_default())
        ),
        Err(error) => Err(error).context("connecting to the event stream"),
    }
}

async fn opened(opening: impl Future<Output = Result<EventSocket>>) -> Result<EventSocket> {
    match tokio::time::timeout(OPEN_LIMIT, opening).await {
        Ok(outcome) => outcome,
        Err(_) => bail!(
            "The Tumpel service did not open the event stream within {} seconds. Run the command again.",
            OPEN_LIMIT.as_secs()
        ),
    }
}

async fn next_frame(socket: &mut EventSocket) -> Option<Utf8Bytes> {
    while let Some(message) = socket.next().await {
        match message {
            Ok(Message::Text(text)) => return Some(text),
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
    None
}

pub(crate) async fn follow_transcript(
    endpoint: &str,
    token: &str,
    session: &EntityId,
    compact: bool,
) -> Result<EventSocket> {
    let url = format!(
        "{}&transcripts=true",
        follow_url(endpoint, None, &[], Some(session.as_str()))?
    );
    let follow = serde_json::to_string(&TranscriptFollow {
        sessions: vec![TranscriptFollowPair {
            compact,
            session_id: session.clone(),
        }]
        .into(),
        type_: TranscriptFollowType::TranscriptFollow,
    })?;
    opened(async {
        let mut socket = connect(url, token).await?;
        socket
            .send(Message::text(follow))
            .await
            .context("following the transcript on the event stream")?;
        while let Some(text) = next_frame(&mut socket).await {
            if let Ok(EventFrame::TranscriptFollowing(_)) = serde_json::from_str(&text) {
                return Ok(socket);
            }
        }
        bail!("The Tumpel service closed the event stream before it followed the transcript. Run the command again.")
    })
    .await
}

fn already_read(text: &str, cursor: i64) -> bool {
    let Ok(EventFrame::TranscriptAppended(appended)) = serde_json::from_str(text) else {
        return false;
    };
    match appended.page {
        TranscriptPage::RawTranscriptPage(page) => page.cursor.0 <= cursor,
        TranscriptPage::CompactTranscriptPage(page) => page.cursor.0 <= cursor,
        TranscriptPage::Unrecognised(_) => false,
    }
}

pub(crate) async fn transcript_changed(socket: &mut EventSocket, cursor: i64) -> bool {
    while let Some(text) = next_frame(socket).await {
        if !already_read(&text, cursor) {
            return true;
        }
    }
    false
}

async fn stream(
    endpoint: &str,
    token: &str,
    mut cursor: Option<i64>,
    event: &[TenantEventType],
    session_ids: &[EntityId],
    mut is_last: impl FnMut(&str, &serde_json::Value) -> Result<bool>,
) -> Result<()> {
    let session = server_session(session_ids).map(EntityId::as_str);
    loop {
        let mut socket = opened(connect(follow_url(endpoint, cursor, event, session)?, token)).await?;
        while let Some(text) = next_frame(&mut socket).await {
            let event: serde_json::Value =
                serde_json::from_str(&text).map_err(|_| crate::unrecognised_response(endpoint))?;
            if serde_json::from_value::<TenantEvent>(event.clone())
                .map_or(true, |decoded| decoded.contains_unrecognised())
            {
                crate::update_message(&crate::unrecognised_response(endpoint));
            }
            cursor = event.get("eventId").and_then(serde_json::Value::as_i64).or(cursor);
            if names_session(&event, session_ids) && is_last(&text, &event)? {
                return Ok(());
            }
        }
        tokio::time::sleep(RECONNECT_AFTER).await;
    }
}

async fn follow(after_event_id: Option<i64>, event: &[TenantEventType], session_id: Vec<String>) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    let session_id = resolved_sessions(&client, &endpoint, session_id).await?;
    stream(
        &endpoint,
        &credentials.token,
        after_event_id,
        event,
        &session_id,
        |text, _| {
            println!("{text}");
            Ok(false)
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_follow_url_turns_https_into_wss_and_carries_every_filter() -> Result<()> {
        let url = follow_url(
            "https://tumpel.example",
            Some(7),
            &[TenantEventType::TurnCompleted, TenantEventType::TurnFailed],
            Some("s1"),
        )?;
        assert_eq!(
            url,
            "wss://tumpel.example/v1/events?afterEventId=7&event=TurnCompleted&event=TurnFailed&sessionId=s1"
        );
        Ok(())
    }

    #[test]
    fn a_session_filter_keeps_only_events_of_those_sessions() {
        let sessions = ["s1", "s2"].map(|session| EntityId::try_from(session).unwrap());
        assert!(names_session(&serde_json::json!({ "sessionId": "s2" }), &sessions));
        assert!(!names_session(&serde_json::json!({ "sessionId": "s3" }), &sessions));
        assert!(!names_session(
            &serde_json::json!({ "event": "HostOffline" }),
            &sessions
        ));
        assert!(names_session(&serde_json::json!({ "event": "HostOffline" }), &[]));
    }

    #[test]
    fn a_turn_filter_keeps_only_events_of_that_turn() {
        let event = serde_json::json!({ "event": "TurnCompleted", "turnId": "t1" });
        assert!(names_turn(&event, Some("t1")));
        assert!(!names_turn(&event, Some("t2")));
        assert!(names_turn(&serde_json::json!({ "event": "HostOffline" }), None));
    }
}
