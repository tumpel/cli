use crate::{shown, unrecognised_response, ProblemText};
use anyhow::Result;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;
use tumpel_api::{Client, ClientInfo, Error, ResponseValue};
use tumpel_api_v84::types::{ListCursor, Problem, ProblemCode, SecretSetPage};

#[derive(Debug, Serialize)]
#[serde(transparent)]
struct V84<T>(T);

impl<T: tumpel_api_v84::ContainsUnrecognised> tumpel_api::ContainsUnrecognised for V84<T> {
    fn contains_unrecognised(&self) -> bool {
        self.0.contains_unrecognised()
    }
}

impl ProblemText for Problem {
    fn is_unrecognised(&self) -> bool {
        matches!(self.code, ProblemCode::Unrecognised(_))
    }

    fn text(&self) -> String {
        format!("{}: {}. {}", self.title, self.detail, self.fix)
    }
}

pub fn client(client: &Client) -> tumpel_api_v84::Client {
    tumpel_api_v84::Client::new_with_client(client.baseurl(), client.client().clone())
}

pub async fn read<P>(
    endpoint: &str,
    fetch: impl AsyncFn(Option<&ListCursor>) -> Result<ResponseValue<P>, Error<Problem>>,
) -> Result<Vec<Value>>
where
    P: DeserializeOwned + Serialize + std::fmt::Debug + tumpel_api_v84::ContainsUnrecognised,
{
    let mut items = Vec::new();
    let mut after = None;
    let mut cursors = HashSet::new();
    loop {
        let response = tokio::time::timeout(Duration::from_secs(30), fetch(after.as_ref()))
            .await
            .map_err(|_| {
                anyhow::anyhow!("reading {endpoint} timed out; check the endpoint and run the command again")
            })?;
        let response = match response {
            Err(Error::InvalidResponsePayload(body, error)) if after.is_none() => {
                match serde_json::from_slice::<Vec<Value>>(&body) {
                    Ok(array) => {
                        let legacy = serde_json::json!({ "items": array, "nextCursor": null });
                        match serde_json::from_value::<P>(legacy.clone()) {
                            Ok(page) => Ok(ResponseValue::new(
                                V84(page),
                                reqwest::StatusCode::OK,
                                reqwest::header::HeaderMap::new(),
                            )),
                            Err(error) => Err(Error::InvalidResponsePayload(legacy.to_string().into(), error)),
                        }
                    }
                    Err(_) => Err(Error::InvalidResponsePayload(body, error)),
                }
            }
            Ok(page) => page.map(V84),
            Err(error) => Err(error),
        };
        let page = shown(response, || endpoint.to_string())?;
        let (Some(Value::Array(rows)), Some(cursor)) = (page.get("items"), page.get("nextCursor")) else {
            return Err(unrecognised_response(endpoint).into());
        };
        items.extend(rows.iter().cloned());
        let next: Option<ListCursor> =
            serde_json::from_value(cursor.clone()).map_err(|_| unrecognised_response(endpoint))?;
        let Some(next) = next else {
            return Ok(items);
        };
        if !cursors.insert(next.clone()) {
            return Err(unrecognised_response(endpoint).into());
        }
        after = Some(next);
    }
}

pub async fn secret_sets(client: &Client) -> Result<Vec<Value>> {
    let v84 = self::client(client);
    let endpoint = format!("{}/v1/secret-sets", client.baseurl());
    read::<SecretSetPage>(&endpoint, async |after| {
        v84.secret_sets_list(after, None, None, None).await
    })
    .await
}
