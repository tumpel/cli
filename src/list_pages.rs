use crate::api::types::Problem;
use crate::api::{ContainsUnrecognised, Error, ResponseValue};
use crate::{shown, unrecognised_response};
use anyhow::Result;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::hash::Hash;

pub async fn read<P, C>(
    endpoint: &str,
    fetch: impl AsyncFn(Option<&C>) -> Result<ResponseValue<P>, Error<Problem>>,
) -> Result<Value>
where
    P: DeserializeOwned + Serialize + std::fmt::Debug + ContainsUnrecognised,
    C: DeserializeOwned + Clone + Eq + Hash,
{
    let mut items = Vec::new();
    let mut after = None;
    let mut cursors = HashSet::new();
    loop {
        let (rows, next) = page::<_, C>(fetch(after.as_ref()).await, endpoint, after.is_none())?;
        items.extend(rows);
        let Some(next) = next else {
            return Ok(Value::Array(items));
        };
        if !cursors.insert(next.clone()) {
            return Err(unrecognised_response(endpoint).into());
        }
        after = Some(next);
    }
}

pub fn page<P, C>(
    response: Result<ResponseValue<P>, Error<Problem>>,
    endpoint: &str,
    allow_array: bool,
) -> Result<(Vec<Value>, Option<C>)>
where
    P: DeserializeOwned + Serialize + std::fmt::Debug + ContainsUnrecognised,
    C: DeserializeOwned,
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
    let cursor = serde_json::from_value(cursor).map_err(|_| unrecognised_response(endpoint))?;
    Ok((legacy.unwrap_or(rows), cursor))
}

pub fn typed<T: DeserializeOwned>(items: Value, endpoint: &str) -> Result<Vec<T>> {
    serde_json::from_value(items).map_err(|_| unrecognised_response(endpoint).into())
}
