//! Signing in through any OpenID Connect provider (decision 8): the authorization code flow with PKCE, a state and a
//! nonce, Mimicway's server being the client. The page never sees a token of the provider, nor the provider a page that
//! asks for a password on its behalf.
//!
//! What the provider says is untrusted until checked: `Provider::read` (its discovery document), `KeySet::claims` and
//! `check_id_token` (who signed the ID token, for whom, for which sign-in), `Person::of` (what the claims make of
//! someone). Nothing is kept of a sign-in under way: the browser holds it (`Attempts`).
use super::accounts::Accounts;
use super::keys::{AuthError, KeySet, http_client, json_of, unavailable};
use super::sessions::{Person, Sessions};
use super::tokens::random_bytes;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::hmac;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;
use url::Url;

/// How long a discovery document is trusted, and how long a provider that failed is left alone.
const DISCOVERY_TTL: Duration = Duration::from_secs(3600);
const DISCOVERY_RETRY: Duration = Duration::from_secs(5);
/// From the page that asks to sign in to its return from the provider, a second factor and a new password included.
const ATTEMPT_SECONDS: u64 = 15 * 60;
/// The clocks of the provider and of this machine may differ by as much.
const LEEWAY_SECONDS: u64 = 60;
/// No provider makes a code, a subject or a name as long.
const MAX_CODE: usize = 8 * 1024;
const MAX_NAME: usize = 256;

/// A text that no log shows.
#[derive(Clone)]
pub struct Secret(String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[secret]")
    }
}

/// The `OIDC_*` variables.
#[derive(Debug, Clone)]
pub struct Settings {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Option<Secret>,
    /// The address of the interface, where the provider sends the browser back.
    pub redirect_uri: String,
    pub scopes: String,
    pub username_claim: String,
    pub groups_claim: String,
    /// Values of the groups claim that let someone in; empty: everyone the provider lets in.
    pub sign_in_groups: Vec<String>,
    /// Values of the groups claim that make a super-admin.
    pub admin_groups: Vec<String>,
    /// Certificates of the authorities trusted for the provider, besides the public ones.
    pub ca_file: Option<PathBuf>,
    /// The issuer that `issuer` replaces, whose names the groups may still hold.
    pub former_issuer: Option<String>,
}

/// The variables without which there is no provider, then those that go with them.
pub(super) const REQUIRED: [&str; 3] = ["OIDC_ISSUER", "OIDC_CLIENT_ID", "OIDC_REDIRECT_URI"];
pub(super) const OPTIONAL: [&str; 8] = [
    "OIDC_CLIENT_SECRET",
    "OIDC_SCOPES",
    "OIDC_USERNAME_CLAIM",
    "OIDC_GROUPS_CLAIM",
    "OIDC_SIGN_IN_GROUPS",
    "OIDC_ADMIN_GROUPS",
    "OIDC_CA_FILE",
    "OIDC_FORMER_ISSUER",
];

impl Settings {
    /// `lookup` gives the value of a variable, trimmed, `None` when it is empty; the required ones are there.
    pub(super) fn read(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let [issuer, client_id, redirect_uri] =
            REQUIRED.map(|name| lookup(name).unwrap_or_default());
        let address = Url::parse(&issuer).ok().filter(is_plain);
        if !address.is_some_and(|url| is_private(&url)) {
            return Err(format!(
                "OIDC_ISSUER: \"{issuer}\" is not an https address without query (http is accepted on this machine only)"
            ));
        }
        let back = Url::parse(&redirect_uri).ok().filter(is_plain);
        // The code comes back there: it never travels in clear (RFC 9700, section 2.6).
        if !back.is_some_and(|url| is_private(&url)) {
            return Err(format!(
                "OIDC_REDIRECT_URI: \"{redirect_uri}\" is not the https address of the interface, as in https://mimicway.example.com/ (http is accepted on this machine only)"
            ));
        }
        let username_claim =
            lookup("OIDC_USERNAME_CLAIM").unwrap_or_else(|| "preferred_username".into());
        // A path could lead to an address under another name than the one whose verification is asked for.
        if username_claim.starts_with('/') {
            return Err(format!(
                "OIDC_USERNAME_CLAIM: \"{username_claim}\" is a path, which only OIDC_GROUPS_CLAIM may be: give the name of a claim, as in email"
            ));
        }
        let scopes = match lookup("OIDC_SCOPES") {
            Some(asked) if asked.split_whitespace().any(|scope| scope == "openid") => asked,
            Some(asked) => format!("openid {asked}"),
            None if username_claim == EMAIL => "openid profile email".into(),
            None => "openid profile".into(),
        };
        let list = |name: &str| super::list(lookup(name));
        Ok(Self {
            issuer,
            client_id,
            client_secret: lookup("OIDC_CLIENT_SECRET").map(Secret),
            redirect_uri,
            scopes,
            username_claim,
            groups_claim: lookup("OIDC_GROUPS_CLAIM").unwrap_or_else(|| "groups".into()),
            sign_in_groups: list("OIDC_SIGN_IN_GROUPS"),
            admin_groups: list("OIDC_ADMIN_GROUPS"),
            ca_file: lookup("OIDC_CA_FILE").map(PathBuf::from),
            former_issuer: lookup("OIDC_FORMER_ISSUER"),
        })
    }

    fn needs_groups(&self) -> bool {
        !self.sign_in_groups.is_empty() || !self.admin_groups.is_empty()
    }

    /// The name of the provider that the login page shows.
    pub fn provider_host(&self) -> String {
        let url = Url::parse(&self.issuer).ok();
        let host = url.as_ref().and_then(Url::host_str);
        host.unwrap_or_default().to_string()
    }
}

const EMAIL: &str = "email";

/// An address without what would be lost or misread on the way: credentials, a query, a fragment.
fn is_plain(url: &Url) -> bool {
    url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.has_host()
}

/// Whether what goes to `url` is read by nobody on the way.
fn is_private(url: &Url) -> bool {
    url.scheme() == "https" || (url.scheme() == "http" && is_loopback(url))
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// What the discovery document says, checked.
#[derive(Debug)]
struct Provider {
    authorization_endpoint: Url,
    token_endpoint: Url,
    jwks_uri: Url,
    userinfo_endpoint: Option<Url>,
    /// The client secret goes in the body of the request, the provider not reading it in a header.
    secret_in_body: bool,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    userinfo_endpoint: Option<String>,
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
    code_challenge_methods_supported: Option<Vec<String>>,
}

impl Provider {
    /// The document of the issuer, or why it cannot be used.
    fn read(document: Discovery, settings: &Settings) -> Result<Self, String> {
        let issuer = &settings.issuer;
        if document.issuer != *issuer {
            return Err(format!(
                "the provider names itself \"{}\": OIDC_ISSUER must be exactly that, not \"{issuer}\"",
                said(&document.issuer)
            ));
        }
        // An issuer reached over the network never has this server speak in clear, not even to its own machine.
        let on_this_machine = Url::parse(issuer).is_ok_and(|url| is_loopback(&url));
        let endpoint = |address: &str| {
            let url = Url::parse(address).ok();
            url.filter(|url| url.scheme() == "https" || (on_this_machine && is_private(url)))
                .ok_or_else(|| {
                    format!(
                        "the provider names an address that is not https: {}",
                        said(address)
                    )
                })
        };
        // A provider that ignores PKCE gives the tokens of a client without a secret to whoever holds the code (RFC 9700,
        // section 4.5.3.2).
        let challenges = document
            .code_challenge_methods_supported
            .unwrap_or_default();
        if settings.client_secret.is_none() && !challenges.iter().any(|one| one == "S256") {
            return Err(
                "the provider does not announce PKCE (S256): a client secret is needed (OIDC_CLIENT_SECRET)".into(),
            );
        }
        let methods = document.token_endpoint_auth_methods_supported;
        let secret_in_body = methods.is_some_and(|methods| {
            let reads = |method: &str| methods.iter().any(|one| one == method);
            !reads("client_secret_basic") && reads("client_secret_post")
        });
        Ok(Self {
            authorization_endpoint: endpoint(&document.authorization_endpoint)?,
            token_endpoint: endpoint(&document.token_endpoint)?,
            jwks_uri: endpoint(&document.jwks_uri)?,
            userinfo_endpoint: document
                .userinfo_endpoint
                .as_deref()
                .map(endpoint)
                .transpose()?,
            secret_in_body,
        })
    }
}

/// A sign-in under way is held by the browser that started it, as a secret of 256 bits and the second it was made. The
/// state, the nonce and the PKCE verifier all derive from it with a key of this process: the server keeps nothing, so
/// that nobody fills its memory by starting sign-ins, and a state made elsewhere, or for another browser, fits no attempt.
struct Attempts(hmac::Key);

impl Attempts {
    fn new() -> Option<Self> {
        Some(Self(hmac::Key::new(hmac::HMAC_SHA256, &random_bytes()?)))
    }

    fn open(&self, now: u64) -> Option<String> {
        let secret = URL_SAFE_NO_PAD.encode(random_bytes()?);
        Some(format!("{secret}.{now}"))
    }

    /// `state`, `nonce` or `verifier`: 43 letters, the least a PKCE verifier may have.
    fn derived(&self, what: &str, attempt: &str) -> String {
        URL_SAFE_NO_PAD.encode(hmac::sign(&self.0, format!("{what}:{attempt}").as_bytes()))
    }

    /// Whether `state` was made for this attempt, not too long ago.
    fn matches(&self, attempt: &str, state: &str, now: u64) -> bool {
        let Ok(state) = URL_SAFE_NO_PAD.decode(state) else {
            return false;
        };
        let made = hmac::verify(&self.0, format!("state:{attempt}").as_bytes(), &state).is_ok();
        let started = attempt.rsplit_once('.').and_then(|(_, at)| at.parse().ok());
        made && started.is_some_and(|at: u64| now.saturating_sub(at) < ATTEMPT_SECONDS)
    }
}

/// Where the browser goes, and what it keeps until it is back.
#[derive(Debug, serde::Serialize)]
pub struct Start {
    pub url: String,
    pub attempt: String,
}

/// Why someone who came back from the provider is not signed in.
#[derive(Debug)]
pub enum NotSignedIn {
    /// The attempt is not this browser's, or is too old; or this server restarted meanwhile.
    NoSuchAttempt,
    /// The provider refuses the code: used already, or too old.
    CodeRefused,
    /// The answer of the provider does not hold: the reason is for the log.
    NotTrusted(String),
    /// The provider lets them in, and the settings of Mimicway do not.
    NotAllowed,
    /// The provider does not say who they are, or says it in a way that is no name.
    NoName(String),
    EmailNotVerified,
    Unavailable(String),
}

impl From<AuthError> for NotSignedIn {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::ProviderUnavailable(why) => Self::Unavailable(why),
            AuthError::InvalidCredentials => Self::CodeRefused,
            other => Self::NotTrusted(other.to_string()),
        }
    }
}

/// Someone the provider vouches for.
#[derive(Debug, PartialEq, Eq)]
pub struct SignedIn {
    pub person: Person,
    /// Their stable identity there.
    pub sub: String,
}

/// The last reading of the discovery document.
type Known = Option<(Instant, Result<Arc<Provider>, String>)>;

struct Inner {
    http: reqwest::Client,
    settings: Settings,
    keys: KeySet,
    /// Locked while the document is read: many who sign in at once make one call.
    provider: Mutex<Known>,
    attempts: Attempts,
}

#[derive(Clone)]
pub struct OpenIdClient {
    inner: Arc<Inner>,
    pub sessions: Sessions,
    pub accounts: Accounts,
}

impl OpenIdClient {
    /// The client of these settings, with who signed in under which name in `data_dir`.
    pub fn open(settings: Settings, data_dir: &Path) -> Result<Self, String> {
        let former = settings.former_issuer.as_deref();
        let accounts = Accounts::open(data_dir, &settings.issuer, former)?;
        let mut http = http_client();
        if let Some(file) = &settings.ca_file {
            let said = |why: &dyn std::fmt::Display| {
                format!(
                    "OIDC_CA_FILE: cannot read certificates from {}: {why}",
                    file.display()
                )
            };
            let pem = std::fs::read(file).map_err(|e| said(&e))?;
            let authorities = reqwest::Certificate::from_pem_bundle(&pem).map_err(|e| said(&e))?;
            if authorities.is_empty() {
                return Err(said(&"it holds none"));
            }
            for authority in authorities {
                http = http.add_root_certificate(authority);
            }
        }
        let http = http.build();
        let http = http.map_err(|e| format!("cannot call the OpenID provider: {e}"))?;
        let attempts = Attempts::new().ok_or("the system gives no random numbers")?;
        Ok(Self {
            inner: Arc::new(Inner {
                keys: KeySet::new(http.clone()),
                http,
                settings,
                provider: Mutex::default(),
                attempts,
            }),
            sessions: Sessions::default(),
            accounts,
        })
    }

    pub fn settings(&self) -> &Settings {
        &self.inner.settings
    }

    /// Reads the discovery document, so that a wrong setting is in the log before anyone signs in.
    pub async fn check(&self) {
        match self.provider().await {
            Ok(provider) => tracing::info!(
                issuer = %self.inner.settings.issuer,
                signs_in_at = %provider.authorization_endpoint,
                "OpenID provider found"
            ),
            Err(why) => {
                tracing::warn!(error = %why, "the OpenID provider cannot be used: nobody can sign in")
            }
        }
    }

    async fn provider(&self) -> Result<Arc<Provider>, AuthError> {
        let mut known = self.inner.provider.lock().await;
        if let Some((read_at, found)) = &*known {
            let kept_for = match found {
                Ok(_) => DISCOVERY_TTL,
                Err(_) => DISCOVERY_RETRY,
            };
            if read_at.elapsed() < kept_for {
                return found.clone().map_err(AuthError::ProviderUnavailable);
            }
        }
        let found = self.discover().await.map(Arc::new);
        *known = Some((Instant::now(), found.clone()));
        found.map_err(AuthError::ProviderUnavailable)
    }

    async fn discover(&self) -> Result<Provider, String> {
        let issuer = &self.inner.settings.issuer;
        let base = issuer.strip_suffix('/').unwrap_or(issuer);
        let url = format!("{base}/.well-known/openid-configuration");
        let answer = self.inner.http.get(&url).send().await;
        let answer = answer.map_err(|e| e.to_string())?;
        if !answer.status().is_success() {
            return Err(format!("{url} answered {}", answer.status()));
        }
        let document = json_of(answer).await.map_err(|e| format!("{url}: {e}"))?;
        Provider::read(document, &self.inner.settings)
    }

    /// Where the browser goes to sign in.
    pub async fn start(&self) -> Result<Start, AuthError> {
        let provider = self.provider().await?;
        let Inner {
            settings, attempts, ..
        } = &*self.inner;
        let attempt = attempts.open(now()).ok_or_else(|| {
            AuthError::ProviderUnavailable("the system gives no random numbers".into())
        })?;
        let mut url = provider.authorization_endpoint.clone();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &settings.client_id)
            .append_pair("redirect_uri", &settings.redirect_uri)
            .append_pair("scope", &settings.scopes)
            .append_pair("state", &attempts.derived("state", &attempt))
            .append_pair("nonce", &attempts.derived("nonce", &attempt))
            .append_pair(
                "code_challenge",
                &challenge_of(&attempts.derived("verifier", &attempt)),
            )
            .append_pair("code_challenge_method", "S256");
        Ok(Start {
            url: url.into(),
            attempt,
        })
    }

    /// Who came back from the provider with this code.
    pub async fn finish(
        &self,
        code: &str,
        state: &str,
        attempt: &str,
    ) -> Result<SignedIn, NotSignedIn> {
        let attempts = &self.inner.attempts;
        if !attempts.matches(attempt, state, now()) {
            return Err(NotSignedIn::NoSuchAttempt);
        }
        if code.is_empty() || code.len() > MAX_CODE {
            return Err(NotSignedIn::CodeRefused);
        }
        let provider = self.provider().await?;
        let verifier = attempts.derived("verifier", attempt);
        let answer = self.exchange(&provider, code, &verifier).await?;
        let settings = &self.inner.settings;
        let claims: Map<String, Value> = self
            .inner
            .keys
            .claims(
                &answer.id_token,
                provider.jwks_uri.as_str(),
                &settings.issuer,
            )
            .await?;
        let nonce = attempts.derived("nonce", attempt);
        let sub = check_id_token(&claims, &settings.client_id, &nonce, now())
            .map_err(NotSignedIn::NotTrusted)?;
        let more = match missing(&claims, settings) {
            true => self.userinfo(&provider, &answer, &sub).await?,
            false => Map::new(),
        };
        let person = person_of(&[&claims, &more], settings)?;
        Ok(SignedIn { person, sub })
    }

    /// Exchanges the code for the tokens of whoever signed in.
    async fn exchange(
        &self,
        provider: &Provider,
        code: &str,
        verifier: &str,
    ) -> Result<Tokens, NotSignedIn> {
        let Inner { http, settings, .. } = &*self.inner;
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &settings.redirect_uri),
            ("code_verifier", verifier),
        ];
        let mut request = http
            .post(provider.token_endpoint.clone())
            .header("accept", "application/json");
        match &settings.client_secret {
            Some(Secret(secret)) if !provider.secret_in_body => {
                request = request.header("authorization", basic(&settings.client_id, secret));
            }
            secret => {
                form.push(("client_id", &settings.client_id));
                if let Some(Secret(secret)) = secret {
                    form.push(("client_secret", secret));
                }
            }
        }
        let answer = request.form(&form).send().await.map_err(unavailable)?;
        let status = answer.status();
        if status.is_success() {
            return Ok(json_of(answer).await?);
        }
        let refusal: Refusal = json_of(answer).await.unwrap_or_default();
        if refusal.error == "invalid_grant" {
            return Err(NotSignedIn::CodeRefused);
        }
        Err(NotSignedIn::Unavailable(format!(
            "the token endpoint answered {status}: {}",
            said(&refusal.error)
        )))
    }

    /// The claims of the UserInfo endpoint, which are about whoever signed in or are not used.
    async fn userinfo(
        &self,
        provider: &Provider,
        tokens: &Tokens,
        sub: &str,
    ) -> Result<Map<String, Value>, NotSignedIn> {
        let (Some(url), Some(token)) = (&provider.userinfo_endpoint, &tokens.access_token) else {
            return Ok(Map::new());
        };
        let request = self.inner.http.get(url.clone()).bearer_auth(token);
        let answer = request.send().await.map_err(unavailable)?;
        if !answer.status().is_success() {
            return Err(NotSignedIn::Unavailable(format!(
                "the UserInfo endpoint answered {}",
                answer.status()
            )));
        }
        let claims: Map<String, Value> = json_of(answer).await?;
        if claims.get("sub").and_then(Value::as_str) != Some(sub) {
            return Err(NotSignedIn::NotTrusted(
                "the UserInfo endpoint speaks of another subject than the ID token".into(),
            ));
        }
        Ok(claims)
    }
}

#[derive(Deserialize)]
struct Tokens {
    id_token: String,
    #[serde(default)]
    access_token: Option<String>,
}

#[derive(Default, Deserialize)]
struct Refusal {
    #[serde(default)]
    error: String,
}

pub(super) fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

fn challenge_of(verifier: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

/// The two parts are encoded before they are joined (RFC 6749, section 2.3.1): a secret may hold a colon.
fn basic(client_id: &str, secret: &str) -> String {
    let encoded =
        |text: &str| -> String { url::form_urlencoded::byte_serialize(text.as_bytes()).collect() };
    let both = format!("{}:{}", encoded(client_id), encoded(secret));
    format!("Basic {}", STANDARD.encode(both))
}

/// A text of the provider, for the log.
fn said(text: &str) -> String {
    text.chars()
        .take(200)
        .collect::<String>()
        .escape_debug()
        .to_string()
}

/// What the ID token must hold besides a signature, an issuer and an end that `KeySet::claims` judged (OpenID Connect
/// Core, section 3.1.3.7). Gives the subject.
fn check_id_token(
    claims: &Map<String, Value>,
    client_id: &str,
    nonce: &str,
    now: u64,
) -> Result<String, String> {
    let text = |name: &str| claims.get(name).and_then(Value::as_str);
    let others = match claims.get("aud") {
        Some(Value::String(one)) if one == client_id => false,
        Some(Value::Array(many)) if many.iter().any(|one| one == client_id) => many.len() > 1,
        _ => return Err("the ID token is for another client".into()),
    };
    // Named with others, this client must be the one the token was issued to; the others are the provider's affair.
    if (others || claims.contains_key("azp")) && text("azp") != Some(client_id) {
        return Err("the ID token was issued to another client".into());
    }
    if text("nonce") != Some(nonce) {
        return Err("the ID token is the one of another sign-in".into());
    }
    match claims.get("iat").and_then(Value::as_f64) {
        None => return Err("the ID token does not say when it was issued".into()),
        Some(at) if at > (now + LEEWAY_SECONDS) as f64 => {
            return Err("the ID token was issued in the future: check the clocks".into());
        }
        Some(_) => {}
    }
    match text("sub") {
        Some(sub) if !sub.is_empty() => Ok(sub.into()),
        _ => Err("the ID token has no subject".into()),
    }
}

/// The claim of the groups, by its name, or by its path when that starts with `/` (`/realm_access/roles`).
fn groups_of<'a>(claims: &'a Map<String, Value>, settings: &Settings) -> Option<&'a Value> {
    let name = settings.groups_claim.as_str();
    match name.strip_prefix('/') {
        None => claims.get(name),
        Some(path) => {
            let (first, rest) = match path.split_once('/') {
                Some((first, rest)) => (first, format!("/{rest}")),
                None => (path, String::new()),
            };
            let first = first.replace("~1", "/").replace("~0", "~");
            claims.get(&first)?.pointer(&rest)
        }
    }
}

/// Whether the ID token leaves out something that the settings need: the provider then says it elsewhere.
fn missing(claims: &Map<String, Value>, settings: &Settings) -> bool {
    let name = &settings.username_claim;
    !claims.contains_key(name)
        || (name == EMAIL && !claims.contains_key("email_verified"))
        || (settings.needs_groups() && groups_of(claims, settings).is_none())
}

/// Who the claims describe, each read in the first of `sources` that holds it.
fn person_of(sources: &[&Map<String, Value>], settings: &Settings) -> Result<Person, NotSignedIn> {
    let named = &settings.username_claim;
    // An address and its verification are read in the same place: one says nothing of the other elsewhere.
    let held = |claims: &&&Map<String, Value>| {
        claims.contains_key(named) && (named != EMAIL || claims.contains_key("email_verified"))
    };
    let source = sources.iter().find(held).or_else(|| {
        let mut sources = sources.iter();
        sources.find(|claims| claims.contains_key(named))
    });
    let source = source.ok_or_else(|| NotSignedIn::NoName(named.clone()))?;
    // Some providers write a boolean as a text.
    let verified = |claims: &Map<String, Value>| match claims.get("email_verified") {
        Some(Value::Bool(verified)) => *verified,
        Some(Value::String(verified)) => verified == "true",
        _ => false,
    };
    if named == EMAIL && !verified(source) {
        return Err(NotSignedIn::EmailNotVerified);
    }
    let username = source.get(named).and_then(Value::as_str);
    let username = username.filter(|name| is_a_name(name));
    let username = username.ok_or_else(|| NotSignedIn::NoName(named.clone()))?;

    let mut groups = sources
        .iter()
        .filter_map(|claims| groups_of(claims, settings));
    let groups: Vec<&str> = match groups.next() {
        Some(Value::String(one)) => vec![one],
        Some(Value::Array(many)) => many.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let one_of = |listed: &[String]| listed.iter().any(|name| groups.contains(&name.as_str()));
    if !settings.sign_in_groups.is_empty() && !one_of(&settings.sign_in_groups) {
        return Err(NotSignedIn::NotAllowed);
    }
    Ok(Person {
        username: username.into(),
        is_super_admin: one_of(&settings.admin_groups),
    })
}

/// A name that is read as it is: no letter that nobody sees, no blank at its ends, and not one of those Mimicway gives
/// itself to an API token or to no one.
fn is_a_name(name: &str) -> bool {
    static UNSEEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\p{C}|\p{Zl}|\p{Zp}|\p{Default_Ignorable_Code_Point}").unwrap()
    });
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name.trim() == name
        && !UNSEEN.is_match(name)
        && !name.starts_with("token:")
        && name != super::middleware::ANONYMOUS
}

#[cfg(test)]
mod tests;
