//! `IdpClient` over HTTPS. Each request starts with the provider's discovery document, so nothing
//! here goes stale.

use std::sync::mpsc::SyncSender;
use std::time::Duration;

use qordia_auth::{
    AccessToken, Claims, ExchangeId, ExposeSecret, IdpAnswer, IdpClient, IdpError, IdpRequest,
    Provider, RefreshToken, Report,
};
use qordia_core::{Limit, backoff, describe};
use qordia_manifest::Auth;
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::Deserialize;
use tokio::runtime::Handle;
use url::Url;
use url::form_urlencoded::Serializer;

use crate::network::{Connections, Network};
use crate::token::verify;
use crate::{FETCH_TIMEOUT, read, tell};

/// How long all the requests for one answer may take.
const DEADLINE: Duration = Duration::from_secs(50);

/// How long the user's name may take. The refresh token waits for it.
const NAME: Duration = Duration::from_secs(3);

/// The wait before the first retry, and how many there are.
const RETRY: Duration = Duration::from_millis(500);
const RETRIES: usize = 3;

/// Talks to the provider from `tasks`, and reports what it says.
#[derive(Clone, Debug)]
pub struct HttpIdp {
    client: Client,
    tasks: Handle,
    reports: SyncSender<Report>,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
    id_token: Option<String>,
}

impl HttpIdp {
    /// A client on `network` whose requests run on `tasks`.
    ///
    /// # Errors
    ///
    /// When the client cannot be made.
    pub fn new(
        network: &Network,
        tasks: Handle,
        reports: SyncSender<Report>,
    ) -> Result<Self, IdpError> {
        // A redirect could take the code or the refresh token elsewhere. Requests come seconds or
        // hours apart, so a connection kept between them may be closing at the provider, and a
        // token request is not safe to send again.
        let client = network
            .client(
                Policy::none(),
                FETCH_TIMEOUT,
                Connections::EachRequest,
                None,
            )
            .map_err(|error| IdpError::Unreachable(describe(&error)))?;
        Ok(Self {
            client,
            tasks,
            reports,
        })
    }

    async fn answer(&self, auth: &Auth, request: IdpRequest) -> Result<IdpAnswer, IdpError> {
        let provider = self.provider(auth).await?;
        match request {
            IdpRequest::Discover => Ok(IdpAnswer::Discovered(provider.authorization)),
            IdpRequest::Redeem {
                code,
                verifier,
                redirect,
            } => {
                // First, so no refresh token is lost if they cannot be had.
                let keys = self.get(provider.keys).await?;
                let form = [
                    ("grant_type", "authorization_code"),
                    ("client_id", &auth.client_id),
                    ("code", code.expose_secret()),
                    ("code_verifier", verifier.expose_secret()),
                    ("redirect_uri", redirect.as_str()),
                ];
                let tokens = self.tokens(provider.token, &form).await?;
                let claims = verify(&tokens.id_token.unwrap_or_default(), &keys);
                let mut claims = claims.map_err(IdpError::from);
                if let (Ok(claims), Some(url)) = (&mut claims, provider.user_info)
                    && claims.lack_name()
                {
                    self.complete(claims, url, &tokens.access_token).await;
                }
                Ok(IdpAnswer::Redeemed {
                    claims: claims.map(Box::new),
                    refresh: tokens.refresh_token.map(RefreshToken::new),
                })
            }
            IdpRequest::Refresh { token, scopes } => {
                let form = [
                    ("grant_type", "refresh_token"),
                    ("client_id", &auth.client_id),
                    ("refresh_token", token.expose()),
                    ("scope", &scopes),
                ];
                let tokens = self.tokens(provider.token, &form).await?;
                Ok(IdpAnswer::Refreshed {
                    access: AccessToken::new(tokens.access_token),
                    lasts: tokens.expires_in.map(Duration::from_secs),
                    refresh: tokens.refresh_token.map(RefreshToken::new),
                })
            }
        }
    }

    /// Asks for the user's name, which the desk can do without.
    async fn complete(&self, claims: &mut Claims, user_info: Url, access_token: &str) {
        let request = self.client.get(user_info).bearer_auth(access_token);
        let answer = tokio::time::timeout(NAME, self.exchange(request)).await;
        if let Ok(Ok((_, user_info))) = answer {
            claims.complete(&user_info);
        } else {
            tracing::warn!("the sign-in provider does not give the user's name");
        }
    }

    async fn end(&self, auth: &Auth, token: &RefreshToken) -> Result<(), IdpError> {
        let Some(revocation) = self.provider(auth).await?.revocation else {
            return Ok(());
        };
        let form = [
            ("client_id", auth.client_id.as_str()),
            ("token", token.expose()),
        ];
        self.exchange(self.post(revocation, &form)).await.map(drop)
    }

    async fn provider(&self, auth: &Auth) -> Result<Provider, IdpError> {
        let document = Provider::document(&auth.issuer)?;
        Provider::parse(&self.get(document).await?, &auth.issuer)
    }

    async fn get(&self, url: Url) -> Result<Vec<u8>, IdpError> {
        let (status, body) = self.exchange(self.client.get(url)).await?;
        if status.is_success() {
            return Ok(body);
        }
        Err(IdpError::Unreachable(status.to_string()))
    }

    async fn tokens(&self, url: Url, form: &[(&str, &str)]) -> Result<Tokens, IdpError> {
        let (status, body) = self.exchange(self.post(url, form)).await?;
        if status.is_success() {
            // The error would quote the answer, and so perhaps a token.
            let unreadable = |_| IdpError::Invalid("it has no tokens".to_owned());
            return serde_json::from_slice(&body).map_err(unreadable);
        }
        // A provider in trouble says nothing about the session.
        let down = status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS;
        let refusal = IdpError::refusal(&body).filter(|_| !down);
        Err(refusal.unwrap_or_else(|| IdpError::Unreachable(status.to_string())))
    }

    fn post(&self, url: Url, form: &[(&str, &str)]) -> RequestBuilder {
        let form = Serializer::new(String::new()).extend_pairs(form).finish();
        let request = self.client.post(url);
        let form_type = "application/x-www-form-urlencoded";
        request.header(CONTENT_TYPE, form_type).body(form)
    }

    /// Sends `request`, again if the provider did not take it. One it may have taken is not sent
    /// twice, as a refresh token may work only once.
    async fn exchange(&self, request: RequestBuilder) -> Result<(StatusCode, Vec<u8>), IdpError> {
        let mut waits = backoff(RETRY, RETRIES);
        loop {
            let again = request.try_clone();
            let again = again.ok_or_else(|| IdpError::Invalid("a stream".to_owned()))?;
            let sent = again.send().await;
            let refused = sent
                .as_ref()
                .map_or_else(reqwest::Error::is_connect, |answer| {
                    let busy = [
                        StatusCode::TOO_MANY_REQUESTS,
                        StatusCode::SERVICE_UNAVAILABLE,
                    ];
                    busy.contains(&answer.status())
                });
            let Some(wait) = waits.next().filter(|_| refused) else {
                let answer = sent.map_err(|error| unreachable(&error))?;
                let status = answer.status();
                let body = read(answer, Limit::ProviderBytes.max()).await;
                let body = body.map_err(|error| unreachable(&error))?;
                let long = || IdpError::Invalid("it is too long".to_owned());
                return Ok((status, body.ok_or_else(long)?));
            };
            tokio::time::sleep(wait).await;
        }
    }
}

impl IdpClient for HttpIdp {
    fn send(&self, id: ExchangeId, auth: &Auth, request: IdpRequest) {
        let (idp, auth) = (self.clone(), auth.clone());
        self.tasks.spawn(async move {
            let answer = tokio::time::timeout(DEADLINE, idp.answer(&auth, request)).await;
            let late = |_| Err(IdpError::Unreachable("it took too long".to_owned()));
            tell(
                &idp.reports,
                Report::Answered(id, answer.unwrap_or_else(late)),
            );
        });
    }

    fn revoke(&self, auth: &Auth, token: RefreshToken) {
        let (idp, auth) = (self.clone(), auth.clone());
        self.tasks.spawn(async move {
            if let Err(error) = idp.end(&auth, &token).await {
                tracing::warn!(%error, "cannot revoke a session at the sign-in provider");
            }
        });
    }
}

fn unreachable(error: &reqwest::Error) -> IdpError {
    IdpError::Unreachable(describe(error))
}

#[cfg(all(test, windows))]
mod tests {
    use std::sync::mpsc::sync_channel;

    use serde_json::json;
    use tokio::runtime::Runtime;

    use super::*;

    #[test]
    fn a_provider_behind_a_proxy_out_of_reach_cannot_be_reached() {
        let tasks = Runtime::new().unwrap();
        let (sender, reports) = sync_channel(1);
        let idp = HttpIdp::new(&Network::cut_off(), tasks.handle().clone(), sender).unwrap();
        let manifest = json!({
            "platform": { "id": "acme", "name": "Acme" }, "apps": [],
            "auth": { "issuer": "https://idp.qordia.test", "clientId": "desk" },
        });
        let location = Url::parse("file:///desk/qordia.json").unwrap();
        let manifest = qordia_manifest::parse(manifest.to_string().as_bytes(), &location).unwrap();
        let refresh = IdpRequest::Refresh {
            token: RefreshToken::new("r1".to_owned()),
            scopes: "openid".to_owned(),
        };
        idp.send(ExchangeId(1), manifest.auth().unwrap(), refresh);
        let report = reports.recv_timeout(Duration::from_secs(30)).unwrap();
        let unreachable = matches!(report, Report::Answered(_, Err(IdpError::Unreachable(_))));
        assert!(unreachable, "{report:?}");
    }
}
