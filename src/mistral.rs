use crate::sessions::id;
use crate::{print_json, shown, signed_in, MistralCommand};
use anyhow::Result;
use tumpel_api::types::MistralSignInStart;

pub async fn mistral(command: MistralCommand) -> Result<()> {
    let (credentials, client) = signed_in()?;
    let endpoint = credentials.endpoint;
    match command {
        MistralCommand::SignIn { secret_set_id } => {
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
            let sign_in = id("mistralSignInId", &mistral_sign_in_id)?;
            print_json(&shown(client.mistral_connections_get_sign_in(&sign_in).await, || {
                format!("{endpoint}/v1/mistral-connection/sign-ins/{mistral_sign_in_id}")
            })?)
        }
    }
}
