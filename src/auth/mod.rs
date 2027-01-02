pub mod accounts;
pub mod keycloak;
pub mod keys;
pub mod middleware;
pub mod openid;
pub mod sessions;
#[cfg(test)]
pub(crate) mod test_provider;
#[cfg(test)]
pub(crate) mod test_realm;
pub mod tokens;

use crate::models::{Group, MockConfig};
use keycloak::KeycloakClient;
use middleware::AuthUser;
use openid::OpenIdClient;
use std::collections::HashSet;
use std::sync::Arc;
use tokens::Scope;

#[derive(Debug, Clone, Default)]
pub struct AuthConfig {
    pub enabled: bool,
    /// Where people sign in; there is one when `enabled`. Shared: these settings are copied for each call.
    pub provider: Option<Arc<Provider>>,
    pub super_admins: Vec<String>,
    /// Whether the UI shows the full reset button when authentication is off (`SHOW_RESET_BUTTON`, hidden by
    /// default); with authentication on, the user's super-admin role decides. Display only: the server checks the
    /// permission itself, and without authentication every caller is an anonymous super-admin anyway.
    pub show_reset_button: bool,
}

#[derive(Debug, Clone)]
pub enum Provider {
    /// `KEYCLOAK_*`: the password typed in Mimicway's own form.
    Keycloak(keycloak::Settings),
    /// `OIDC_*`: the page of the provider.
    OpenId(openid::Settings),
}

/// The provider at work.
#[derive(Clone)]
pub enum SignIn {
    Password(KeycloakClient),
    Redirect(OpenIdClient),
}

impl SignIn {
    /// `None` without authentication. `data_dir` holds who signed in under which name.
    pub fn open(
        config: &AuthConfig,
        data_dir: &std::path::Path,
    ) -> Result<Option<Arc<Self>>, String> {
        let Some(provider) = config.provider.as_deref().filter(|_| config.enabled) else {
            return Ok(None);
        };
        Ok(Some(Arc::new(match provider {
            Provider::Keycloak(settings) => Self::Password(KeycloakClient::new(settings.clone())),
            Provider::OpenId(settings) => {
                Self::Redirect(OpenIdClient::open(settings.clone(), data_dir)?)
            }
        })))
    }
}

const KEYCLOAK: [&str; 3] = ["KEYCLOAK_URL", "KEYCLOAK_REALM", "KEYCLOAK_CLIENT_ID"];
const KEYCLOAK_ISSUER: &str = "KEYCLOAK_ISSUER";

impl AuthConfig {
    /// The authentication settings, or a message naming what is missing when authentication is enabled without a
    /// provider (Mimicway then refuses to start rather than run half-protected).
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(crate::settings::env)
    }

    /// Whether authentication is off although the environment seems to want it.
    pub fn off_by_mistake() -> bool {
        Self::seems_off_by_mistake(crate::settings::env)
    }

    /// `AUTH_ENABLED` is neither `true` nor `false`, or a provider is named for nothing.
    fn seems_off_by_mistake(lookup: impl Fn(&str) -> Option<String>) -> bool {
        let is = |value: &str, word: &str| value.eq_ignore_ascii_case(word);
        match set(&lookup, "AUTH_ENABLED") {
            Some(value) if is(&value, "true") => false,
            Some(value) if !is(&value, "false") => true,
            _ => Provider::VARIABLES
                .iter()
                .any(|names| names.iter().any(|name| set(&lookup, name).is_some())),
        }
    }

    fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let is_true =
            |name: &str| set(&lookup, name).is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let enabled = is_true("AUTH_ENABLED");
        Ok(Self {
            enabled,
            provider: match enabled {
                true => Some(Arc::new(Provider::from_lookup(&lookup)?)),
                false => None,
            },
            super_admins: list(lookup("SUPER_ADMINS")),
            show_reset_button: is_true("SHOW_RESET_BUTTON"),
        })
    }

    pub fn is_super_admin(&self, username: &str) -> bool {
        self.super_admins.iter().any(|sa| sa == username)
    }

    /// The names that open something: those of the groups, and the super-admins.
    pub fn names_that_open<'a>(&'a self, groups: &'a [Group]) -> HashSet<&'a str> {
        let of_groups = groups
            .iter()
            .flat_map(|g| g.admins.iter().chain(&g.members));
        let names = of_groups.chain(&self.super_admins);
        names.map(String::as_str).collect()
    }
}

impl Provider {
    const VARIABLES: [&[&str]; 4] = [
        &KEYCLOAK,
        &[KEYCLOAK_ISSUER],
        &openid::REQUIRED,
        &openid::OPTIONAL,
    ];

    /// The table of decision 8: which way in the variables turn on, an empty one counting as not set.
    fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let set = |name: &str| set(&lookup, name);
        let any = |names: &[&str]| names.iter().any(|name| set(name).is_some());
        let missing = |names: &[&str]| {
            let missing = names.iter().filter(|name| set(name).is_none());
            missing.copied().collect::<Vec<_>>().join(", ")
        };
        let [keycloak, its_issuer, openid, its_options] = Self::VARIABLES.map(any);
        let (keycloak, openid) = (keycloak || its_issuer, openid || its_options);
        if keycloak && openid {
            return Err(
                "AUTH_ENABLED=true with both KEYCLOAK_* and OIDC_* variables: keep one of the two ways to sign in"
                    .into(),
            );
        }
        let required = match (keycloak, openid) {
            (false, false) => {
                return Err(format!(
                    "AUTH_ENABLED=true requires a provider: {}, or {} for Keycloak by password",
                    openid::REQUIRED.join(", "),
                    KEYCLOAK.join(", ")
                ));
            }
            (true, _) => KEYCLOAK,
            _ => openid::REQUIRED,
        };
        let missing = missing(&required);
        if !missing.is_empty() {
            return Err(format!(
                "AUTH_ENABLED=true requires {}: missing {missing}",
                required.join(", ")
            ));
        }
        if openid {
            return openid::Settings::read(set).map(Self::OpenId);
        }
        let [url, realm, client_id] = KEYCLOAK.map(|name| set(name).unwrap_or_default());
        let issuer = set(KEYCLOAK_ISSUER).unwrap_or_default();
        Ok(Self::Keycloak(keycloak::Settings {
            url,
            realm,
            client_id,
            issuer: issuer.trim_end_matches('/').into(),
        }))
    }
}

/// The value of a setting without the blanks around it, an empty one counting as not set.
fn set(lookup: impl Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    let value = lookup(name)?.trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// The entries of a setting, separated by commas.
fn list(value: Option<String>) -> Vec<String> {
    let value = value.unwrap_or_default();
    let entries = value.split(',').map(|s| s.trim().to_string());
    entries.filter(|s| !s.is_empty()).collect()
}

/// Whether `user` may read a service, and change it: whoever belongs to its group, and an API token that names it.
pub fn can_access_service(
    user: &AuthUser,
    service: &crate::models::Service,
    groups: &[Group],
) -> bool {
    if user.is_super_admin {
        return true;
    }
    match &service.group_name {
        None => false,
        Some(name) => groups
            .iter()
            .any(|g| g.name == *name && belongs_to(user, g)),
    }
}

/// Whether `user` sees a group and what it holds.
pub fn belongs_to(user: &AuthUser, group: &Group) -> bool {
    user.is_super_admin
        || match &user.token {
            // Never its members: a person may have the name a token goes by.
            Some(token) => token.groups.contains(&group.name),
            None => group.admins.contains(&user.username) || group.members.contains(&user.username),
        }
}

/// Whether `user` may create a service in a group, and change its tables and its situations.
pub fn can_write_in_group(user: &AuthUser, group: &Group) -> bool {
    user.is_super_admin
        || match &user.token {
            Some(token) => token.scope == Scope::Write && token.groups.contains(&group.name),
            None => group.admins.contains(&user.username),
        }
}

/// Whether `user` may rename a group, delete it and choose its members. Never a token but an admin one: whoever steals
/// it would make themselves a member, and keep what it opens past its end.
pub fn can_manage_group(user: &AuthUser, group: &Group) -> bool {
    user.is_super_admin || (user.token.is_none() && group.admins.contains(&user.username))
}

pub fn visible_services(user: &AuthUser, config: &MockConfig) -> Vec<crate::models::Service> {
    let services = config.services.iter();
    services
        .filter(|s| can_access_service(user, s, &config.groups))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Group, MockConfig, Service, WsdlMode};
    use crate::settings::vars;

    fn test_config() -> AuthConfig {
        AuthConfig {
            enabled: true,
            super_admins: vec!["admin1".into()],
            ..Default::default()
        }
    }

    fn person(username: &str, is_super_admin: bool) -> AuthUser {
        AuthUser {
            username: username.into(),
            is_super_admin,
            token: None,
        }
    }

    fn test_groups() -> Vec<Group> {
        vec![Group {
            name: "team-a".into(),
            code: "tma01".into(),
            admins: vec!["lead-a".into()],
            members: vec!["dev-a1".into(), "dev-a2".into()],
            tables: Default::default(),
            situations: Vec::new(),
        }]
    }

    fn test_service(group: Option<&str>) -> Service {
        Service {
            tables: Default::default(),
            collections: Vec::new(),
            name: "svc".into(),
            listen_path: "/v1/*".into(),
            real_target_url: "http://svc:80".into(),
            is_mocked: true,
            rewrite_directory_urls: false,
            group_name: group.map(String::from),
            wsdl_mode: WsdlMode::default(),
            fake_data_locale: None,
            clock: None,
            rules: vec![],
            automatic: None,
        }
    }

    #[test]
    fn super_admin_from_config() {
        let cfg = test_config();
        assert!(cfg.is_super_admin("admin1"));
        assert!(!cfg.is_super_admin("nobody"));
    }

    #[test]
    fn super_admin_can_access_any_service() {
        let groups = test_groups();
        assert!(can_access_service(
            &person("admin1", true),
            &test_service(Some("team-a")),
            &groups
        ));
        assert!(can_access_service(
            &person("admin1", true),
            &test_service(None),
            &groups
        ));
    }

    #[test]
    fn group_member_can_access_own_service() {
        let groups = test_groups();
        assert!(can_access_service(
            &person("dev-a1", false),
            &test_service(Some("team-a")),
            &groups
        ));
        assert!(can_access_service(
            &person("lead-a", false),
            &test_service(Some("team-a")),
            &groups
        ));
    }

    #[test]
    fn outsider_cannot_access_service() {
        let groups = test_groups();
        assert!(!can_access_service(
            &person("outsider", false),
            &test_service(Some("team-a")),
            &groups
        ));
    }

    #[test]
    fn no_group_service_only_super_admin() {
        let groups = test_groups();
        assert!(!can_access_service(
            &person("dev-a1", false),
            &test_service(None),
            &groups
        ));
    }

    #[test]
    fn can_manage_group_admin_or_super() {
        let group = &test_groups()[0];
        assert!(can_manage_group(&person("lead-a", false), group));
        assert!(can_manage_group(&person("anyone", true), group));
        assert!(!can_manage_group(&person("dev-a1", false), group));
    }

    #[test]
    fn visible_services_filters_by_group() {
        let config = MockConfig {
            services: vec![
                test_service(Some("team-a")),
                Service {
                    name: "svc-b".into(),
                    group_name: Some("team-b".into()),
                    ..test_service(None)
                },
            ],
            groups: test_groups(),
        };
        let visible = visible_services(&person("dev-a1", false), &config);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].name, "svc");
    }

    #[test]
    fn member_cannot_manage_group() {
        let group = &test_groups()[0];
        assert!(!can_manage_group(&person("dev-a1", false), group));
        assert!(!can_manage_group(&person("dev-a2", false), group));
    }

    #[test]
    fn group_admin_can_manage() {
        let group = &test_groups()[0];
        assert!(can_manage_group(&person("lead-a", false), group));
    }

    #[test]
    fn super_admin_can_manage_any_group() {
        let group = &test_groups()[0];
        assert!(can_manage_group(&person("random-user", true), group));
    }

    #[test]
    fn service_with_group_visible_to_members() {
        let config = MockConfig {
            services: vec![test_service(Some("team-a"))],
            groups: test_groups(),
        };
        assert_eq!(visible_services(&person("dev-a1", false), &config).len(), 1);
        assert_eq!(visible_services(&person("dev-a2", false), &config).len(), 1);
        assert_eq!(
            visible_services(&person("outsider", false), &config).len(),
            0
        );
        assert_eq!(visible_services(&person("admin1", true), &config).len(), 1);
    }

    #[test]
    fn show_reset_button_defaults_to_false() {
        let cfg = AuthConfig::from_lookup(vars(&[])).unwrap();
        assert!(!cfg.show_reset_button);
    }

    #[test]
    fn show_reset_button_true_from_env() {
        let cfg = AuthConfig::from_lookup(vars(&[("SHOW_RESET_BUTTON", "true")])).unwrap();
        assert!(cfg.show_reset_button);
    }

    /// The table of decision 8, every combination of its variables: each set, empty or absent.
    #[test]
    fn the_way_to_sign_in_follows_from_the_settings_alone() {
        let values = [
            ("KEYCLOAK_URL", "https://kc.example.com"),
            ("KEYCLOAK_REALM", "realm"),
            ("KEYCLOAK_CLIENT_ID", "mimicway"),
            ("OIDC_ISSUER", "https://id.example.com"),
            ("OIDC_CLIENT_ID", "mimicway"),
            ("OIDC_REDIRECT_URI", "https://mimicway.example.com/"),
        ];
        // A file of variables written on Windows ends its lines with a carriage return.
        let written = ["false", "1", "TRUE", "true\r"].map(Some);
        for auth in [None].into_iter().chain(written) {
            for set in 0..1_u32 << values.len() {
                let given = |n: usize| set & (1 << n) != 0;
                let mut pairs: Vec<(&str, &str)> = values
                    .iter()
                    .enumerate()
                    .map(|(n, (name, value))| (*name, if given(n) { *value } else { " " }))
                    .collect();
                pairs.extend(auth.map(|value| ("AUTH_ENABLED", value)));
                let read = AuthConfig::from_lookup(vars(&pairs));
                let of = |from: usize| (from..from + 3).filter(|n| given(*n)).count();
                let way = match (&read, auth) {
                    (Err(_), _) => "refused",
                    (Ok(config), _) if !config.enabled => "open",
                    (Ok(config), _) => match config.provider.as_deref() {
                        Some(Provider::Keycloak(_)) => "password",
                        Some(Provider::OpenId(_)) => "redirect",
                        None => "half-protected",
                    },
                };
                let expected = match (auth, of(0), of(3)) {
                    (None | Some("false" | "1"), ..) => "open",
                    (_, 3, 0) => "password",
                    (_, 0, 3) => "redirect",
                    _ => "refused",
                };
                assert_eq!(way, expected, "AUTH_ENABLED {auth:?}, {pairs:?}: {read:?}");
                let warned = AuthConfig::seems_off_by_mistake(vars(&pairs));
                let mistaken = way == "open" && (auth == Some("1") || set != 0);
                assert_eq!(warned, mistaken, "AUTH_ENABLED {auth:?}, {pairs:?}");
                // What is missing is named, and nothing else.
                if let (Err(said), Some("TRUE"), true) = (&read, auth, of(0) == 0 || of(3) == 0) {
                    for (n, (name, _)) in values.iter().enumerate() {
                        let asked = (of(0) == 0 && of(3) == 0) || (of(0) > 0) == (n < 3);
                        assert_eq!(said.contains(name), asked, "{said}");
                        if let (Some((_, missing)), true) = (said.split_once("missing"), asked) {
                            assert_eq!(missing.contains(name), !given(n), "{said}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn an_option_of_one_way_never_goes_unread_in_the_other() {
        let keycloak = [
            ("AUTH_ENABLED", "true"),
            ("KEYCLOAK_URL", "https://kc.example.com"),
            ("KEYCLOAK_REALM", "realm"),
            ("KEYCLOAK_CLIENT_ID", "mimicway"),
        ];
        for option in openid::OPTIONAL {
            let pairs = [&keycloak[..], &[(option, "x")]].concat();
            let said = AuthConfig::from_lookup(vars(&pairs)).unwrap_err();
            assert!(said.contains("both"), "{option}: {said}");
        }
    }

    #[test]
    fn the_keycloak_settings_are_read_and_trimmed() {
        let cfg = AuthConfig::from_lookup(vars(&[
            ("AUTH_ENABLED", "TRUE"),
            ("KEYCLOAK_URL", "https://kc.example.com"),
            ("KEYCLOAK_REALM", "realm"),
            ("KEYCLOAK_CLIENT_ID", "mimicway"),
            (
                "KEYCLOAK_ISSUER",
                " https://login.example.com/realms/realm/ ",
            ),
            ("SUPER_ADMINS", " alice, ,bob "),
        ]))
        .unwrap();
        assert!(cfg.enabled);
        let Some(Provider::Keycloak(settings)) = cfg.provider.as_deref() else {
            panic!("not Keycloak");
        };
        assert_eq!(settings.issuer, "https://login.example.com/realms/realm");
        assert_eq!(cfg.super_admins, vec!["alice", "bob"]);
    }
}
