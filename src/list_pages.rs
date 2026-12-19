use crate::{shown, unrecognised_response};
use anyhow::Result;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use tumpel_api::types::{ListCursor, Problem};
use tumpel_api::{ContainsUnrecognised, Error, ResponseValue};

pub async fn read<P>(
    endpoint: &str,
    fetch: impl AsyncFn(Option<&ListCursor>) -> Result<ResponseValue<P>, Error<Problem>>,
) -> Result<Value>
where
    P: DeserializeOwned + Serialize + std::fmt::Debug + ContainsUnrecognised,
{
    let mut items = Vec::new();
    let mut after = None;
    let mut cursors = HashSet::new();
    loop {
        let (rows, cursor, _) = page(fetch(after.as_ref()).await, endpoint, after.is_none())?;
        items.extend(rows);
        let next: Option<ListCursor> = serde_json::from_value(cursor).map_err(|_| unrecognised_response(endpoint))?;
        let Some(next) = next else {
            return Ok(Value::Array(items));
        };
        if !cursors.insert(next.clone()) {
            return Err(unrecognised_response(endpoint).into());
        }
        after = Some(next);
    }
}

pub fn page<P>(
    response: Result<ResponseValue<P>, Error<Problem>>,
    endpoint: &str,
    allow_array: bool,
) -> Result<(Vec<Value>, Value, bool)>
where
    P: DeserializeOwned + Serialize + std::fmt::Debug + ContainsUnrecognised,
{
    let mut legacy = None;
    let response = match response {
        Err(Error::InvalidResponsePayload(body, error)) if allow_array => {
            if let Ok(array) = serde_json::from_slice::<Vec<Value>>(&body) {
                legacy = Some(array.clone());
                let wrapped = serde_json::json!({ "items": array, "nextCursor": null });
                match serde_json::from_value::<P>(wrapped.clone()) {
                    Ok(page) => Ok(ResponseValue::new(
                        page,
                        reqwest::StatusCode::OK,
                        reqwest::header::HeaderMap::new(),
                    )),
                    Err(error) => Err(Error::InvalidResponsePayload(wrapped.to_string().into(), error)),
                }
            } else {
                Err(Error::InvalidResponsePayload(body, error))
            }
        }
        response => response,
    };
    let mut page = shown(response, || endpoint.to_string())?;
    let (Some(Value::Array(rows)), Some(cursor)) = (
        page.get_mut("items").map(Value::take),
        page.get_mut("nextCursor").map(Value::take),
    ) else {
        return Err(unrecognised_response(endpoint).into());
    };
    let is_legacy = legacy.is_some();
    Ok((legacy.unwrap_or(rows), cursor, is_legacy))
}

pub fn typed<T: DeserializeOwned>(items: Value, endpoint: &str) -> Result<Vec<T>> {
    serde_json::from_value(items).map_err(|_| unrecognised_response(endpoint).into())
}
