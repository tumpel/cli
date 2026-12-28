use crate::api::types::MistralSignInStart;
use crate::sessions::id;
use crate::{print_json, shown, signed_in, signed_in_within, MistralCommand, SLOW_REQUEST_LIMIT};
use anyhow::Result;

pub async fn mistral(command: MistralCommand) -> Result<()> {
    match command {
        MistralCommand::SignIn { secret_set_id } => {
            let (credentials, client) = signed_in_within(SLOW_REQUEST_LIMIT)?;
            let endpoint = credentials.endpoint;
            let body = MistralSignInStart {
                secret_set_id: id("secretSetId", &secret_set_id)?,
            };
            let sign_in = shown(client.mistral_connections_sign_in(&body).await, || {
                format!("{endpoint}/v1/mistral-connection/sign-in")
            })?;
            eprintln!("open signInUrl in a browser and approve the sign-in on Mistral before expiresAt, then run tumpel mistral get-sign-in with the mistralSignInId; the key goes into the secret set as MISTRAL_API_KEY and is never shown");
            print_json(&sign_in)
        }
        MistralCommand::GetSignIn { mistral_sign_in_id } => {
            let (credentials, client) = signed_in()?;
            let endpoint = credentials.endpoint;
            let sign_in = id("mistralSignInId", &mistral_sign_in_id)?;
            print_json(&shown(client.mistral_connections_get_sign_in(&sign_in).await, || {
                format!("{endpoint}/v1/mistral-connection/sign-ins/{mistral_sign_in_id}")
            })?)
        }
    }
}
