//! What a super-admin may ask of the tokens, and what a token does beyond the table of the calls (`access_tests.rs`).
use crate::server::api::authz_tests::start;
use reqwest::StatusCode;
use serde_json::{Value, json};

fn asked(name: &str, scope: &str, groups: &[&str]) -> Value {
    json!({"name": name, "scope": scope, "groups": groups, "expires_in_days": 30})
}

#[tokio::test]
async fn the_secret_is_said_once_and_ends_with_the_token() {
    let app = start().await;
    let (status, made) = app
        .post(
            "root",
            "/tokens",
            asked("ci", "read", &["team-a", "team-a"]),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let secret = made["secret"].as_str().unwrap();
    let (status, listed) = app.get("root", "/tokens").await;
    assert_eq!(status, StatusCode::OK);
    let mut without = made.clone();
    without.as_object_mut().unwrap().remove("secret");
    assert_eq!(listed, json!([without]));
    assert_eq!(listed[0]["groups"], json!(["team-a"]));
    assert_eq!(listed[0]["created_by"], "root");

    let (status, me) = app.get(secret, "/auth/me").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        me,
        json!({"username": "token:ci", "is_super_admin": false, "groups": [{"name": "team-a", "role": "member"}]})
    );
    let (_, config) = app.get(secret, "/config").await;
    assert_eq!(config["groups"].as_array().unwrap().len(), 1);
    assert_eq!(config["services"][0]["name"], "billing");
    let (status, said) = app
        .put(
            secret,
            "/groups/team-a/services/billing/toggle",
            json!({"is_mocked": false}),
        )
        .await;
    assert_eq!(
        (status, &said["error"]),
        (StatusCode::FORBIDDEN, &json!("This API token only reads."))
    );

    let (status, _) = app.delete("root", "/tokens/ci").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, said) = app.get(secret, "/config").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        said["error"],
        "This API token does not exist, or was revoked."
    );
    let (status, _) = app.delete("root", "/tokens/ci").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_token_that_makes_no_sense_is_refused_in_words() {
    let app = start().await;
    let mut endless = asked("ci", "read", &["team-a"]);
    endless.as_object_mut().unwrap().remove("expires_in_days");
    let days = |days: u64| json!({"name": "ci", "scope": "admin", "expires_in_days": days});
    for (body, says) in [
        (asked("", "admin", &[]), "1 to 64 letters"),
        (asked(&"a".repeat(65), "admin", &[]), "1 to 64 letters"),
        (asked("a b", "admin", &[]), "1 to 64 letters"),
        (days(0), "1 to 366 days"),
        (days(367), "1 to 366 days"),
        (asked("ci", "write", &[]), "at least one group"),
        (asked("ci", "admin", &["team-a"]), "names none"),
        (
            asked("ci", "read", &["team-x"]),
            "\"team-x\" does not exist",
        ),
        (asked("ci", "owner", &["team-a"]), "owner"),
        (endless, "expires_in_days"),
    ] {
        let (status, said) = app.post("root", "/tokens", body.clone()).await;
        assert!(status.is_client_error(), "{body}: {status}");
        let said = said["error"].as_str().unwrap_or_default().to_string();
        assert!(said.contains(says), "{body}: {said}");
    }
    assert_eq!(app.get("root", "/tokens").await.1, json!([]));
    let (status, _) = app.post("root", "/tokens", days(366)).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = app.post("root", "/tokens", days(1)).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_token_follows_its_group_and_never_opens_the_next_of_that_name() {
    let app = start().await;
    let (_, made) = app
        .post("root", "/tokens", asked("ci", "write", &["team-a"]))
        .await;
    let secret = made["secret"].as_str().unwrap();
    let renamed = json!({"name": "crew", "code": "tmaaa"});
    let (status, _) = app.put("alice", "/groups/team-a", renamed).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app.get(secret, "/groups/crew/services/billing").await;
    assert_eq!(status, StatusCode::OK);
    // The name is free again, and anyone may take it.
    let taken = json!({"name": "team-a", "code": "other", "admins": [], "members": []});
    let (status, _) = app.post("dave", "/groups", taken).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = app.get(secret, "/groups/team-a").await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = app.delete("alice", "/groups/crew").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let again = json!({"name": "crew", "code": "crew2", "admins": [], "members": []});
    let (status, _) = app.post("dave", "/groups", again).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = app.get(secret, "/groups/crew").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(app.get("root", "/tokens").await.1[0]["groups"], json!([]));
}

#[tokio::test]
async fn a_token_leaves_nothing_that_goes_on_after_it() {
    let app = start().await;
    let (_, writer) = app
        .post("root", "/tokens", asked("ci", "write", &["team-a"]))
        .await;
    let writer = writer["secret"].as_str().unwrap();
    let billing = "/groups/team-a/services/billing";
    let (status, _) = app
        .put(
            writer,
            &format!("{billing}/toggle"),
            json!({"is_mocked": false}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let observe = format!("{billing}/observe");
    let (status, said) = app
        .post(writer, &observe, json!({"mode": "automatic"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let said = said["error"].as_str().unwrap();
    assert!(said.contains("outlasts an API token"), "{said}");
    let (status, _) = app
        .post("alice", &observe, json!({"mode": "automatic"}))
        .await;
    assert!(status.is_success(), "{status}");

    let (_, admin) = app
        .post("root", "/tokens", asked("all", "admin", &[]))
        .await;
    let admin = admin["secret"].as_str().unwrap();
    let group = json!({"name": "team-c", "code": "tmccc", "admins": ["dave"], "members": []});
    let (status, made) = app.post(admin, "/groups", group.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(made["admins"], json!(["dave"]));
    // What the comparison says of a group is what creating it answers.
    let mut group = group;
    group["name"] = json!("team-d");
    group["code"] = json!("tmddd");
    let file = json!({"services": [], "groups": [group]});
    for (who, state) in [(admin, "new"), ("dave", "new"), (writer, "refused")] {
        let (_, compared) = app.post(who, "/config/compare", file.clone()).await;
        let found = compared["groups"][0]["state"].as_str().unwrap();
        assert_eq!(found.to_lowercase(), state, "{compared}");
    }
}

#[tokio::test]
async fn no_token_is_made_while_everyone_is_a_super_admin() {
    use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};
    let data_dir = temp_data_dir("tokens-auth-off");
    let config = crate::models::MockConfig::empty();
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let tokens = state.api_tokens.clone();
    let root = serve(crate::server::build_router(state, &data_dir)).await;
    let request = reqwest::Client::new().post(format!("{root}/api/tokens"));
    let answer = request.json(&asked("ci", "admin", &[])).send().await;
    assert_eq!(answer.unwrap().status().as_u16(), 400);
    assert!(tokens.list().is_empty());
}

/// The body of a call comes as slowly as its sender wants, and the token was judged before it.
#[tokio::test]
async fn a_call_begun_before_the_revocation_does_nothing_after_it() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let app = start().await;
    let (_, made) = app
        .post("root", "/tokens", asked("ci", "write", &["team-a"]))
        .await;
    let secret = made["secret"].as_str().unwrap();
    let address = app.root().strip_prefix("http://").unwrap();
    let mut slow = tokio::net::TcpStream::connect(address).await.unwrap();
    let toggled = r#"{"is_mocked": false}"#;
    let head = format!(
        "PUT /api/groups/team-a/services/billing/toggle HTTP/1.1\r\nhost: a\r\nconnection: close\r\n\
content-type: application/json\r\nauthorization: Bearer {secret}\r\ncontent-length: {}\r\n\r\n",
        toggled.len()
    );
    slow.write_all(head.as_bytes()).await.unwrap();
    // Long enough for the server to judge the headers; if it is not, the call is refused all the same.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let (status, _) = app.delete("root", "/tokens/ci").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    slow.write_all(toggled.as_bytes()).await.unwrap();
    let mut answer = String::new();
    slow.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
    let (_, service) = app.get("root", "/groups/team-a/services/billing").await;
    assert_eq!(service["is_mocked"], true);
}

#[tokio::test]
async fn a_revocation_the_disk_refuses_is_said_and_stays_to_be_done() {
    use crate::auth::tokens::{ApiToken, ApiTokens, Scope};
    let data_dir = crate::server::test_support::temp_data_dir("tokens-disk");
    let own = data_dir.join("tokens");
    std::fs::create_dir_all(&own).unwrap();
    let tokens = ApiTokens::open(&own, Some(&crate::models::MockConfig::empty())).unwrap();
    let app = crate::server::api::authz_tests::start_with_tokens(tokens.clone()).await;
    let token = ApiToken::new("ci".into(), Scope::Admin, vec![], "root".into(), 1);
    let secret = tokens.add(token).unwrap();
    tokens.keep(&secret).unwrap();
    std::fs::remove_dir_all(&own).unwrap();
    let (status, said) = app.delete("root", "/tokens/ci").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let said = said["error"].as_str().unwrap();
    assert!(said.contains("refused from now on"), "{said}");
    assert_eq!(
        app.get(&secret, "/config").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(app.get("root", "/tokens").await.1[0]["revoked"], true);
    std::fs::create_dir_all(&own).unwrap();
    assert_eq!(
        app.delete("root", "/tokens/ci").await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(app.get("root", "/tokens").await.1, json!([]));
}

/// A check waits behind others, for as long as they last, and answers with the calls and the rights of when it is judged.
#[tokio::test]
async fn a_check_that_waited_behind_others_answers_no_token_revoked_meanwhile() {
    let app = start().await;
    let (_, made) = app
        .post("root", "/tokens", asked("ci", "read", &["team-a"]))
        .await;
    let secret = made["secret"].as_str().unwrap();
    // Every place taken: this test alone does it, the others wait a moment.
    let busy = crate::server::verify::JUDGES.acquire_many(2).await.unwrap();
    let revoked = async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let (status, _) = app.delete("root", "/tokens/ci").await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        drop(busy);
    };
    let checked = app.post(secret, "/verify", json!({ "count": 0 }));
    let ((status, _), ()) = tokio::join!(checked, revoked);
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
