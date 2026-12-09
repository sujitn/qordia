//! A desk with a broker, and what it did.

use core::time::Duration;

use qordia_auth::fakes::{FakeEntropy, id_token};
use qordia_auth::{
    AccessToken, Action, AuthError, Broker, Claims, ExchangeId, IdpAnswer, IdpError, IdpRequest,
    Input, RefreshToken, Report, SecretString, Secrets, check_scopes,
};
use qordia_core::Timestamp;
use qordia_manifest::App;
use serde_json::{Value, json};
use url::Url;

pub(crate) const ISSUER: &str = "https://login.acme.example";

/// A clock far enough from 1970 for any sign-in time.
pub(crate) const NOW: Timestamp = Timestamp::from_millis(1_796_211_045_000);

pub(crate) struct Desk {
    pub(crate) app: App,
    pub(crate) broker: Broker<u32>,
    pub(crate) now: Timestamp,
    entropy: FakeEntropy,
    /// What the broker wants done, oldest first.
    pub(crate) actions: Vec<Action<u32>>,
}

/// A desk with the session policy `session`, as in the manifest.
pub(crate) fn desk(session: &Value) -> Desk {
    desk_with(session, &["openid", "trades"])
}

/// As [`desk`], whose app declares `scopes`.
pub(crate) fn desk_with(session: &Value, scopes: &[&str]) -> Desk {
    build(&json!({ "session": session }), scopes, None)
}

/// A desk that grants `roles`, as its manifest's `auth.roles` says.
pub(crate) fn desk_granting(roles: &Value) -> Desk {
    build(&json!({ "roles": roles }), &["openid", "trades"], None)
}

/// A desk that may work for `grace` when it cannot reach its provider, as machine policy says.
pub(crate) fn desk_offline(grace: Duration) -> Desk {
    build(&json!({}), &["openid", "trades"], Some(grace))
}

/// A desk whose `auth` section also has the fields of `extra`.
fn build(extra: &Value, scopes: &[&str], offline: Option<Duration>) -> Desk {
    let auth = json!({ "issuer": ISSUER, "clientId": "desk", "scopes": scopes });
    let manifest = json!({
        "platform": { "id": "acme", "name": "Acme" },
        "apps": [{
            "appId": "blotter", "title": "Blotter", "type": "web",
            "details": { "url": "blotter.html" }, "auth": { "scopes": scopes },
        }],
        "auth": changed(auth, extra),
    });
    let location = Url::parse("file:///desk/qordia.json").unwrap();
    let mut manifest = qordia_manifest::parse(manifest.to_string().as_bytes(), &location).unwrap();
    if let Some(grace) = offline {
        manifest.limit_offline(grace);
    }
    Desk {
        app: manifest.apps()[0].clone(),
        broker: Broker::new(manifest.desk_id(), manifest.auth().unwrap()),
        now: NOW,
        entropy: FakeEntropy::default(),
        actions: Vec::new(),
    }
}

impl Desk {
    pub(crate) fn give(&mut self, input: Input<u32>) {
        self.actions.extend(self.broker.handle(self.now, input));
    }

    pub(crate) fn take(&mut self) -> Vec<Action<u32>> {
        core::mem::take(&mut self.actions)
    }

    /// The computer ticks once after `time`: after a minute or more, as when it wakes.
    pub(crate) fn pass(&mut self, time: Duration) {
        self.now = self.now.saturating_add(time);
        self.give(Input::Tick(Duration::ZERO));
    }

    /// The computer stays awake for `time`, and ticks every 30 seconds.
    pub(crate) fn wait(&mut self, time: Duration) {
        let until = self.now.saturating_add(time);
        while self.now < until {
            self.pass(
                until
                    .saturating_since(self.now)
                    .min(Duration::from_secs(30)),
            );
        }
    }

    /// Nobody touches the computer for `time`.
    pub(crate) fn idle(&mut self, time: Duration) {
        self.now = self.now.saturating_add(time);
        self.give(Input::Tick(time));
    }

    pub(crate) fn begin_sign_in(&mut self, reply: u32) {
        let redirect = Url::parse("http://localhost:1/callback").unwrap();
        let secrets = Secrets::new("acme", &self.entropy).unwrap();
        self.give(Input::SignIn {
            redirect,
            secrets,
            reply,
        });
    }

    pub(crate) fn ask(&mut self, scope: &str, reply: u32) {
        let scopes = check_scopes(&self.app, &[scope.to_owned()]).unwrap();
        self.give(Input::Token { scopes, reply });
    }

    pub(crate) fn report(&mut self, id: ExchangeId, answer: Result<IdpAnswer, IdpError>) {
        self.give(Input::Report(Report::Answered(id, answer)));
    }

    /// The one request sent since the last look.
    pub(crate) fn sent(&mut self) -> (ExchangeId, IdpRequest) {
        let sent = self.take().into_iter().filter_map(|action| match action {
            Action::Send(id, request) => Some((id, request)),
            _ => None,
        });
        let mut sent: Vec<_> = sent.collect();
        assert_eq!(sent.len(), 1, "{sent:?}");
        sent.remove(0)
    }

    /// The claims of a good ID token for a sign-in on `page`, changed by `change`.
    pub(crate) fn claims(&self, page: &Url, change: &Value) -> Claims {
        let claims = id_token(self.broker.auth(), "alice", &field(page, "nonce"), self.now);
        serde_json::from_value(changed(claims, change)).unwrap()
    }

    /// The one request for an access token sent since the last look: its id, the refresh token
    /// and the scopes.
    pub(crate) fn sent_refresh(&mut self) -> (ExchangeId, String, String) {
        match self.sent() {
            (id, IdpRequest::Refresh { token, scopes }) => (id, token.expose().to_owned(), scopes),
            (_, other) => panic!("{other:?}"),
        }
    }

    /// The answers given since the last look.
    pub(crate) fn replies(&mut self) -> Vec<(u32, Result<Option<String>, AuthError>)> {
        let replies = self.take().into_iter().filter_map(|action| match action {
            Action::Reply(to, answer) => {
                Some((to, answer.map(|t| t.map(|t| t.expose().to_owned()))))
            }
            _ => None,
        });
        replies.collect()
    }

    /// The user starts to sign in, and the browser shows this page.
    pub(crate) fn at_the_provider(&mut self) -> Url {
        self.begin_sign_in(0);
        let (id, request) = self.sent();
        assert!(matches!(request, IdpRequest::Discover));
        self.report(id, Ok(IdpAnswer::Discovered(authorization())));
        let opened = self.take().into_iter().find_map(|action| match action {
            Action::Open(page) => Some(page),
            _ => None,
        });
        opened.expect("a page")
    }

    /// The browser comes back from `page`. Returns the request that redeems the code.
    pub(crate) fn come_back(&mut self, page: &Url) -> ExchangeId {
        self.give(redirected(&field(page, "state"), "code=c1"));
        self.sent().0
    }

    /// Signs the user `sub` in, with the refresh token `refresh`.
    pub(crate) fn sign_in(&mut self, sub: &str, refresh: &str) {
        self.sign_in_with(&json!({ "sub": sub }), refresh);
    }

    /// Signs the user in with an ID token changed by `change`, and the refresh token `refresh`.
    pub(crate) fn sign_in_with(&mut self, change: &Value, refresh: &str) {
        let page = self.at_the_provider();
        let id = self.come_back(&page);
        let claims = self.claims(&page, change);
        self.report(id, Ok(redeemed(claims, refresh)));
    }
}

pub(crate) fn authorization() -> Url {
    Url::parse(&format!("{ISSUER}/authorize?tenant=acme")).unwrap()
}

/// `object` with the fields of `change`.
pub(crate) fn changed(mut object: Value, change: &Value) -> Value {
    for (name, value) in change.as_object().unwrap() {
        object[name] = value.clone();
    }
    object
}

pub(crate) fn redirected(state: &str, query: &str) -> Input<u32> {
    let url = format!("http://localhost:1/callback?{query}&state={state}");
    Input::Report(Report::Redirected(Url::parse(&url).unwrap()))
}

pub(crate) fn field(url: &Url, name: &str) -> String {
    let mut fields = url.query_pairs();
    let found = fields.find(|(key, _)| key == name);
    found.expect(name).1.into_owned()
}

pub(crate) fn redeemed(claims: Claims, refresh: &str) -> IdpAnswer {
    IdpAnswer::Redeemed {
        claims: Ok(Box::new(claims)),
        refresh: Some(RefreshToken::new(refresh.to_owned())),
    }
}

/// An access token that lasts an hour, and perhaps a new refresh token.
pub(crate) fn refreshed(access: &str, refresh: Option<&str>) -> IdpAnswer {
    IdpAnswer::Refreshed {
        access: AccessToken::new(access.to_owned()),
        lasts: Some(Duration::from_hours(1)),
        refresh: refresh.map(|token| RefreshToken::new(token.to_owned())),
    }
}

/// What `actions` put in the secret store, one after the other: a session, or nothing.
pub(crate) fn kept(actions: &[Action<u32>]) -> Vec<Option<SecretString>> {
    let kept = actions.iter().filter_map(|action| match action {
        Action::Save(secret) => Some(Some(secret.clone())),
        Action::Clear => Some(None),
        _ => None,
    });
    kept.collect()
}

/// The refreshes `actions` ask for, with their scopes.
pub(crate) fn refreshes(actions: &[Action<u32>]) -> Vec<(ExchangeId, String)> {
    let sent = actions.iter().filter_map(|action| match action {
        Action::Send(id, IdpRequest::Refresh { scopes, .. }) => Some((*id, scopes.clone())),
        _ => None,
    });
    sent.collect()
}

/// The refresh tokens `actions` revoke.
pub(crate) fn revoked(actions: &[Action<u32>]) -> Vec<&str> {
    let revoked = actions.iter().filter_map(|action| match action {
        Action::Revoke(token) => Some(token.expose()),
        _ => None,
    });
    revoked.collect()
}
