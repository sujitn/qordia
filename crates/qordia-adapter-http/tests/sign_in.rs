//! Signing in against a provider and a browser on loopback.
#![cfg(test)]

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{ConnectInfo, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use qordia_adapter_http::{HttpIdp, Network, SystemBrowser};
use qordia_auth::{
    Browser, ExchangeId, IdpAnswer, IdpClient, IdpError, IdpRequest, RefreshToken, Report,
};
use qordia_manifest::Auth;
use serde_json::{Value, json};
use tokio::runtime::Runtime;
use url::Url;

/// A provider that gives these answers to token requests, last first, and keeps what it was sent
/// and where from.
#[derive(Clone, Default)]
struct Provider {
    answers: Arc<Mutex<Vec<(u16, Value)>>>,
    forms: Arc<Mutex<Vec<String>>>,
    peers: Arc<Mutex<Vec<SocketAddr>>>,
    issuer: String,
}

impl Provider {
    fn answer(&self, uri: &Uri, body: &str) -> Response {
        let Self { issuer, .. } = self;
        let document = json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}/authorize"),
            "token_endpoint": format!("{issuer}/token"),
            "jwks_uri": format!("{issuer}/keys"),
            "revocation_endpoint": format!("{issuer}/revoke"),
            "userinfo_endpoint": format!("{issuer}/me"),
        });
        let (status, answer) = match uri.path() {
            "/.well-known/openid-configuration" => (200, document),
            "/keys" => (200, json!({ "keys": [] })),
            _ => {
                self.forms.lock().unwrap().push(format!("{uri} {body}"));
                self.answers.lock().unwrap().pop().unwrap()
            }
        };
        let location = [(header::LOCATION, format!("{issuer}/elsewhere"))];
        let status = StatusCode::from_u16(status).unwrap();
        (status, location, answer.to_string()).into_response()
    }
}

struct Desk {
    tasks: Runtime,
    auth: Auth,
    provider: Provider,
    reports: Receiver<Report>,
    sender: SyncSender<Report>,
}

/// A desk whose provider gives `answers`, last first.
fn desk(answers: Vec<(u16, Value)>) -> Desk {
    let tasks = Runtime::new().unwrap();
    let listener = tasks.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let listener = listener.unwrap();
    let issuer = format!("http://{}", listener.local_addr().unwrap());
    let provider = Provider {
        answers: Arc::new(Mutex::new(answers)),
        issuer: issuer.clone(),
        ..Provider::default()
    };
    let answer = |State(provider): State<Provider>,
                  ConnectInfo(peer): ConnectInfo<SocketAddr>,
                  uri: Uri,
                  body: String| async move {
        provider.peers.lock().unwrap().push(peer);
        provider.answer(&uri, &body)
    };
    let app = Router::new().fallback(answer).with_state(provider.clone());
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    );
    tasks.spawn(server.into_future());
    let manifest = json!({
        "platform": { "id": "acme", "name": "Acme" }, "apps": [],
        "auth": { "issuer": issuer, "clientId": "desk" },
    });
    let location = Url::parse("file:///desk/qordia.json").unwrap();
    let manifest = qordia_manifest::parse(manifest.to_string().as_bytes(), &location).unwrap();
    let (sender, reports) = sync_channel(8);
    Desk {
        tasks,
        auth: manifest.auth().unwrap().clone(),
        provider,
        reports,
        sender,
    }
}

impl Desk {
    fn idp(&self) -> HttpIdp {
        let network = Network::new(&[], &[]).unwrap();
        HttpIdp::new(&network, self.tasks.handle().clone(), self.sender.clone()).unwrap()
    }

    fn ask(&self, request: IdpRequest) -> Result<IdpAnswer, IdpError> {
        self.ask_on(&self.idp(), request)
    }

    fn ask_on(&self, idp: &HttpIdp, request: IdpRequest) -> Result<IdpAnswer, IdpError> {
        idp.send(ExchangeId(7), &self.auth, request);
        match self.reports.recv_timeout(Duration::from_secs(20)).unwrap() {
            Report::Answered(ExchangeId(7), answer) => answer,
            other => panic!("{other:?}"),
        }
    }

    fn refresh(&self) -> Result<IdpAnswer, IdpError> {
        self.ask(IdpRequest::Refresh {
            token: RefreshToken::new("r 1".to_owned()),
            scopes: "openid trades".to_owned(),
        })
    }
}

#[test]
fn a_refresh_gives_the_tokens_the_provider_sends() {
    let tokens = json!({ "access_token": "a1", "expires_in": 60, "refresh_token": "r2" });
    let desk = desk(vec![(200, tokens)]);
    let Ok(IdpAnswer::Refreshed {
        access,
        lasts,
        refresh,
    }) = desk.refresh()
    else {
        panic!("no tokens")
    };
    assert_eq!(
        (access.expose(), lasts),
        ("a1", Some(Duration::from_secs(60)))
    );
    assert_eq!(refresh.unwrap().expose(), "r2");
    let form =
        "/token grant_type=refresh_token&client_id=desk&refresh_token=r+1&scope=openid+trades";
    assert_eq!(*desk.provider.forms.lock().unwrap(), [form]);
    let found = desk.ask(IdpRequest::Discover).unwrap();
    let page = format!("{}/authorize", desk.auth.issuer);
    assert!(matches!(found, IdpAnswer::Discovered(url) if url.as_str() == page));
}

#[test]
fn a_code_is_redeemed_only_for_a_signed_id_token() {
    let tokens = json!({ "access_token": "a1", "refresh_token": "r1", "id_token": "x.y.z" });
    let desk = desk(vec![(200, tokens)]);
    let answer = desk.ask(IdpRequest::Redeem {
        code: "c1".to_owned().into(),
        verifier: "v1".to_owned().into(),
        redirect: Url::parse("http://localhost:1/callback").unwrap(),
    });
    // The refresh token comes along, to be revoked.
    let Ok(IdpAnswer::Redeemed { claims, refresh }) = answer else {
        panic!("{answer:?}")
    };
    assert!(matches!(claims, Err(IdpError::Invalid(_))), "{claims:?}");
    assert_eq!(refresh.unwrap().expose(), "r1");
    let form = desk.provider.forms.lock().unwrap().remove(0);
    let sent = "&code=c1&code_verifier=v1&redirect_uri=http%3A%2F%2Flocalhost%3A1%2Fcallback";
    assert!(form.ends_with(sent), "{form}");
}

#[test]
fn only_a_refusal_ends_the_session() {
    let refusal = json!({ "error": "invalid_grant" });
    for (answer, expected) in [
        (
            (400, refusal.clone()),
            IdpError::Ended("invalid_grant".to_owned()),
        ),
        (
            (502, refusal),
            IdpError::Unreachable("502 Bad Gateway".to_owned()),
        ),
        (
            (200, json!({ "refresh_token": "r2" })),
            IdpError::Invalid("it has no tokens".to_owned()),
        ),
    ] {
        assert_eq!(desk(vec![answer]).refresh().unwrap_err(), expected);
    }
}

#[test]
fn a_busy_provider_is_asked_again_and_a_redirect_not_followed() {
    let tokens = (200, json!({ "access_token": "a1" }));
    let busy = desk(vec![tokens, (503, json!("busy"))]);
    assert!(busy.refresh().is_ok());
    let moved = desk(vec![
        (200, json!({ "access_token": "a1" })),
        (307, json!("")),
    ]);
    assert!(matches!(moved.refresh(), Err(IdpError::Unreachable(_))));
    assert_eq!(moved.provider.forms.lock().unwrap().len(), 1);
}

#[test]
fn each_request_to_the_provider_has_a_connection_of_its_own() {
    let desk = desk(vec![(200, json!({ "access_token": "a" }))]);
    let idp = desk.idp();
    desk.ask_on(&idp, IdpRequest::Discover).unwrap();
    let refresh = IdpRequest::Refresh {
        token: RefreshToken::new("r 1".to_owned()),
        scopes: "openid".to_owned(),
    };
    desk.ask_on(&idp, refresh).unwrap();
    let peers = desk.provider.peers.lock().unwrap().clone();
    let connections: HashSet<_> = peers.iter().collect();
    assert_eq!((connections.len(), peers.len()), (3, 3), "{peers:?}");
}

#[test]
fn a_session_is_revoked_at_the_provider() {
    let desk = desk(vec![(200, json!(""))]);
    desk.idp()
        .revoke(&desk.auth, RefreshToken::new("r1".to_owned()));
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(50));
        if !desk.provider.forms.lock().unwrap().is_empty() {
            break;
        }
    }
    let form = "/revoke client_id=desk&token=r1";
    assert_eq!(*desk.provider.forms.lock().unwrap(), [form]);
}

#[test]
fn the_browser_comes_back_to_a_loopback_address() {
    let desk = desk(Vec::new());
    let browser = SystemBrowser::new(desk.tasks.handle().clone(), desk.sender.clone());
    let redirect = Url::parse("http://localhost/callback").unwrap();
    let first = browser.listen(&redirect).unwrap();
    // The same port again, as with one the provider knows.
    let address = browser.listen(&first).unwrap();
    assert_eq!(address, first);
    let visit = |path: &str| {
        let url = address.join(path).unwrap();
        #[expect(
            clippy::disallowed_methods,
            reason = "a stand-in for the user's browser"
        )]
        let visit = async { reqwest::get(url).await.unwrap() };
        desk.tasks.block_on(visit)
    };
    assert_eq!(visit("/favicon.ico").status(), StatusCode::NOT_FOUND);
    assert_eq!(visit("/callback?code=c&state=s").status(), StatusCode::OK);
    let Ok(Report::Redirected(back)) = desk.reports.try_recv() else {
        panic!("the visit is not reported")
    };
    assert_eq!(back, address.join("/callback?code=c&state=s").unwrap());
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let taken = Url::parse(&format!("http://localhost:{port}/callback")).unwrap();
    assert!(browser.listen(&taken).is_err());
}
