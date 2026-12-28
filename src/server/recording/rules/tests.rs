// The rules of a recording, judged by the engine that will run them: each recorded request is given to
// `MatchEngine::first_match`, and the answer of the rule it finds must be the one the backend gave last. The requests
// are drawn (`any_recording`): few paths, names and values, so that requests often differ by one field, repeat, or get
// the same answer. What this does not see: the copy of the traffic and the server that answers with the rules, which
// `server::recording::tests` judges with a real backend.
use super::*;
use crate::server::recording::Held;
use proptest::prelude::*;

fn entry(seq: u64, method: &str, target: &str, body: &str, answer: &str) -> Arc<Entry> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let content_type = match body.as_bytes().first() {
        Some(b'{' | b'[') => Some("application/json"),
        Some(b'<') => Some("text/xml"),
        Some(b'-') => Some("multipart/form-data; boundary=b"),
        Some(_) if body.contains('=') => Some("application/x-www-form-urlencoded"),
        _ => None,
    };
    Arc::new(Entry {
        seq,
        method: method.into(),
        sub_path: path.into(),
        path_params: BTreeMap::new(),
        query: url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect(),
        negotiation: BTreeMap::new(),
        content_type: content_type.map(str::to_string),
        body: body.as_bytes().to_vec(),
        status: 200,
        headers: vec![("content-type".into(), "text/plain".into())],
        answer: answer.into(),
        own: None,
        held: Held::new(&Arc::default()),
    })
}

fn gets(calls: &[(&str, &str)]) -> Vec<Arc<Entry>> {
    calls
        .iter()
        .enumerate()
        .map(|(i, (target, answer))| entry(i as u64, "GET", target, "", answer))
        .collect()
}

fn posts(calls: &[(&str, &str)]) -> Vec<Arc<Entry>> {
    calls
        .iter()
        .enumerate()
        .map(|(i, (body, answer))| entry(i as u64, "POST", "/ws", body, answer))
        .collect()
}

fn plan_of(entries: &[Arc<Entry>]) -> Planned {
    let empty = crate::models::MockConfig {
        services: vec![],
        groups: vec![],
    };
    plan(
        entries,
        &vec![1; entries.len()],
        &Covers::from_config(&empty),
        &Seeds::drawn(),
        &Choices::default(),
    )
}

/// The rules, each as its conditions then its answer.
fn said(planned: &Planned) -> Vec<String> {
    let one = |c: &Condition| {
        let name = match &c.source {
            ConditionSource::QueryParam(n) => format!("?{n}"),
            ConditionSource::PathParam(n) | ConditionSource::FormField(n) => n.clone(),
            ConditionSource::Header(n) => format!("{n}:"),
            ConditionSource::JsonPointer(n) | ConditionSource::XPath(n) => n.clone(),
            ConditionSource::BodyRaw => "body".into(),
        };
        match &c.operator {
            Operator::Eq(value) => format!("{name}={value}"),
            Operator::Exists => name,
            other => format!("{name} {other:?}"),
        }
    };
    let rules = planned.rules.iter().map(|recorded| {
        let rule = &recorded.rule;
        let mut parts: Vec<String> = rule.conditions.any_of.iter().map(one).collect();
        if !parts.is_empty() {
            parts = vec![format!("({})", parts.join(" or "))];
        }
        parts.extend(rule.conditions.all_of.iter().map(one));
        format!("{} -> {}", parts.join(" & "), literal(rule))
    });
    rules.collect()
}

fn literal(rule: &Rule) -> &str {
    match rule.response.body.as_slice() {
        [BodyFragment::Literal { value }] => value,
        other => panic!("not one literal text: {other:?}"),
    }
}

/// The requests that the rules answer otherwise than the backend did.
fn wrong(entries: &[Arc<Entry>], planned: &Planned) -> Vec<String> {
    let rules: Vec<Rule> = planned.rules.iter().map(|r| r.rule.clone()).collect();
    entries
        .iter()
        .filter(|entry| {
            MatchEngine::first_match(&rules, &entry.request())
                .is_none_or(|(rule, _)| literal(rule) != entry.answer)
        })
        .map(|e| {
            format!(
                "{} {:?} {:?}",
                e.sub_path,
                e.query,
                String::from_utf8_lossy(&e.body)
            )
        })
        .collect()
}

#[test]
fn a_request_seen_once_is_asked_for_in_full() {
    let planned = plan_of(&gets(&[
        ("/orders?page=1&size=10", "a"),
        ("/orders/7", "b"),
    ]));
    assert_eq!(said(&planned), ["?page=1 & ?size=10 -> a", " -> b"]);
}

#[test]
fn a_field_is_left_out_only_when_the_recording_shows_that_it_changes_nothing() {
    // Two requests are not enough evidence; three are, and what they share stays asked for.
    let two = gets(&[("/s?q=a&_=1", "x"), ("/s?q=a&_=2", "x")]);
    assert_eq!(
        said(&plan_of(&two)),
        ["?_=1 & ?q=a -> x", "?_=2 & ?q=a -> x"]
    );
    let three = gets(&[
        ("/s?q=a&_=1", "x"),
        ("/s?q=a&_=2", "x"),
        ("/s?q=a&_=3", "x"),
    ]);
    assert_eq!(said(&plan_of(&three)), ["?q=a -> x"]);
}

#[test]
fn one_field_decides_when_each_of_its_values_is_seen_twice() {
    let entries = gets(&[
        ("/s?q=a&_=1&l=fr", "x"),
        ("/s?q=a&_=2&l=fr", "x"),
        ("/s?q=b&_=3&l=fr", "x"),
        ("/s?q=b&_=4&l=fr", "x"),
        ("/s?q=c&_=5&l=fr", "y"),
        ("/s?q=c&_=6&l=fr", "y"),
    ]);
    let planned = plan_of(&entries);
    assert_eq!(
        said(&planned),
        [
            "?l=fr & ?q=c -> y".replace("?l=fr & ?q=c", "?q=c & ?l=fr"),
            "(?q=a or ?q=b) & ?l=fr -> x".into()
        ]
        .into_iter()
        .rev()
        .collect::<Vec<String>>()
    );
    // The values of `q` seen once: every request is asked for in full.
    let once = plan_of(&entries[..5]);
    assert_eq!(once.rules.len(), 5);
}

#[test]
fn a_request_that_says_more_is_tried_first() {
    let planned = plan_of(&gets(&[("/s?q=a", "x"), ("/s?q=a&p=2", "y"), ("/s", "z")]));
    assert_eq!(said(&planned), ["?p=2 & ?q=a -> y", "?q=a -> x", " -> z"]);
}

#[test]
fn soap_operations_of_one_address_are_told_apart() {
    let envelope =
        |inside: &str| format!("<e:Envelope xmlns:e=\"u\"><e:Body>{inside}</e:Body></e:Envelope>");
    let (one, two, three) = (
        envelope("<Get><id>1</id></Get>"),
        envelope("<Get><id>2</id></Get>"),
        envelope("<List/>"),
    );
    let entries = posts(&[(&one, "a"), (&two, "b"), (&three, "c"), ("ping", "d")]);
    let planned = plan_of(&entries);
    assert_eq!(
        said(&planned),
        [
            "Envelope/Body/Get/id=1 & Envelope/Body/Get -> a",
            "Envelope/Body/Get/id=2 & Envelope/Body/Get -> b",
            "Envelope/Body/List -> c",
            "body=ping -> d"
        ]
    );
    assert_eq!(wrong(&entries, &planned), [""; 0]);
}

#[test]
fn a_body_whose_fields_do_not_tell_is_compared_whole() {
    // The order of a list of objects' members, a `null`, a long text: no field a condition reads.
    let long = |c: &str| format!("{{\"query\": \"{}\"}}", c.repeat(400));
    let entries = posts(&[
        (&long("a"), "x"),
        (&long("b"), "y"),
        ("[null]", "z"),
        ("[]", "t"),
    ]);
    let planned = plan_of(&entries);
    assert_eq!(planned.changed, 0);
    assert!(said(&planned).iter().all(|rule| rule.starts_with("body=")));
    assert_eq!(wrong(&entries, &planned), [""; 0]);
}

#[test]
fn the_same_request_for_two_forms_of_answer_is_told_by_its_header() {
    let mut entries = gets(&[("/doc", "<a/>"), ("/doc", "{}")]);
    for (entry, accept) in entries
        .iter_mut()
        .zip(["application/xml", "application/json"])
    {
        let entry = Arc::get_mut(entry).unwrap();
        entry.negotiation.insert("accept", accept.into());
    }
    let planned = plan_of(&entries);
    assert_eq!(
        said(&planned),
        [
            "accept:=application/json -> {}",
            "accept:=application/xml -> <a/>"
        ]
    );
}

/// The shapes in which a request gives a value to a name: the parameters, then the body.
const SHAPES: &[(&str, &str)] = &[
    ("NAME=VALUE&a=1", ""),
    ("fields[NAME]=VALUE", ""),
    ("name=NAME&value=VALUE", ""),
    ("next=https://h/cb?x=1%26NAME=VALUE", ""),
    ("", "a=1&NAME=VALUE"),
    ("", "a=1&a[NAME]=VALUE"),
    ("", "name=NAME&value=VALUE"),
    ("", r#"{"a": 1, "NAME": "VALUE"}"#),
    ("", r#"{"in": [{"NAME": "VALUE"}]}"#),
    ("", r#"{"NAME": {"value": "VALUE"}}"#),
    (
        "",
        r#"[{"name": "x", "value": 1}, {"name": "NAME", "value": "VALUE"}]"#,
    ),
    ("", r#"{"text": "{\"NAME\": \"VALUE\"}"}"#),
    ("", r#"{"text": "<r><NAME>VALUE</NAME></r>"}"#),
    (
        "",
        r#"{"query": "mutation { log(NAME: \"VALUE\") { id } }"}"#,
    ),
    ("", "<r><a>1</a><NAME>VALUE</NAME></r>"),
    ("", "<r><NAME type='x'><text>VALUE</text></NAME></r>"),
    ("", "<r><param name='NAME'>VALUE</param></r>"),
    ("", "<r><p><name>NAME</name><value>VALUE</value></p></r>"),
    ("", "<r NAME='VALUE'/>"),
    (
        "",
        "<e:Envelope xmlns:e='u'><e:Header><s:NAME xmlns:s='v'>VALUE</s:NAME></e:Header><e:Body><Op/></e:Body></e:Envelope>",
    ),
    (
        "",
        "<e:Envelope xmlns:e='u'><e:Body><Op><a:NAME xmlns:a='v'>VALUE</a:NAME></Op></e:Body></e:Envelope>",
    ),
    // Not read as a field: past the longest value, past the last field.
    ("", r#"{"a": 1, "NAME": "VALUE FILL"}"#),
    ("", r#"{"many": [MANY], "NAME": "VALUE"}"#),
    (
        "",
        r#"{"many": [MANY], "in": [{"name": "NAME", "value": "VALUE"}]}"#,
    ),
];

/// The two requests that give `name` one value then another, each with an answer of its own.
fn given(shape: &(&str, &str), name: &str, values: [&str; 2]) -> Vec<Arc<Entry>> {
    let fill = |text: &str, value: &str| {
        text.replace("NAME", name)
            .replace("VALUE", value)
            .replace("FILL", &"q".repeat(400))
            .replace("MANY", &vec!["1"; 80].join(","))
    };
    let mut entries = Vec::new();
    for (i, value) in values.into_iter().enumerate() {
        let (query, body) = (fill(shape.0, value), fill(shape.1, value));
        let answer = i.to_string();
        entries.push(entry(
            i as u64,
            "POST",
            &format!("/s?{query}"),
            &body,
            &answer,
        ));
    }
    entries
}

fn written(planned: &Planned) -> String {
    let rules: Vec<_> = planned.rules.iter().map(|r| &r.rule).collect();
    serde_json::to_string(&rules).unwrap()
}

#[test]
fn no_credential_is_written_whatever_its_name_and_its_shape() {
    let names = [
        "password",
        "newPassword",
        "password_confirmation",
        "motDePasse",
        "mdp",
        "pwd",
        "Passwort",
        "pin",
        "client_secret",
        "secretKey",
        "api-key",
        "access_key",
        "AWSAccessKeyId",
        "app_key",
        "consumer_key",
        "encryption_key",
        "access_token",
        "nextAccessToken",
        "async_token",
        "refreshToken",
        "id_token_hint",
        "client_assertion",
        "assertion",
        "bearer",
        "jwt",
        "auth",
        "Authorization",
        "authorization_code",
        "authCode",
        "device_code",
        "code_verifier",
        "JSESSIONID",
        "PHPSESSID",
        "session_id",
        "_csrf",
        "X-XSRF-TOKEN",
        "otp",
        "otpCode",
        "smsCode",
        "totp",
        "cvv2",
        "securityCode",
        "cardNumber",
        "connectionString",
        "hmac",
        "sig",
        "X-Amz-Signature",
        "SAMLResponse",
        "user_pass",
        "userPwd",
        "old_pwd",
        "dbPass",
        "pinCode",
        "cvvCode",
        "token_value",
        "f:pin",
        "authKey",
        "creditCard",
        "card_no",
    ];
    for name in names {
        for shape in SHAPES {
            let entries = given(shape, name, ["Zx81-hidden-Q", "Zx82-hidden-Q"]);
            let written = written(&plan_of(&entries));
            assert!(!written.contains("hidden"), "{name} {shape:?}\n{written}");
        }
    }
}

#[test]
fn an_ordinary_field_is_told_by_its_value_whatever_its_shape() {
    let words = ["Lyon-12", "Nice-13"];
    let uuids = [
        "0b2c7d1e-5a4f-4c3b-9e8d-7f6a5b4c3d2e",
        "1b2c7d1e-5a4f-4c3b-9e8d-7f6a5b4c3d2e",
    ];
    for (name, values) in [
        ("city", words),
        ("secretary", words),
        ("passwordless", words),
        ("nextPageToken", words),
        ("continuation_token", words),
        ("design", words),
        ("passenger", words),
        ("spinner", words),
        ("$skiptoken", words),
        ("paginationToken", words),
        ("title", ["Visual Basic 2019", "Visual Basic 2022"]),
        ("search", ["PIN: 75001", "PIN: 75002"]),
        ("tokens", words),
        ("tokenType", words),
        ("username", words),
        ("code", ["FR", "BE"]),
        ("code", ["FR-2024-000000001", "FR-2024-000000002"]),
        (
            "key",
            ["documents/2024/report-1.pdf", "documents/2024/report-2.pdf"],
        ),
        ("key", uuids),
        ("state", ["California", "Nevada"]),
        ("ticket", ["INC0012345678901", "INC0012345678902"]),
        ("site", ["https://h/a?b=1", "https://h/a?b=2"]),
        (
            "comment",
            ["Ask for a new password at the desk", "The token was lost"],
        ),
    ] {
        for shape in SHAPES {
            let entries = given(shape, name, values);
            let planned = plan_of(&entries);
            assert_eq!(
                planned.changed,
                0,
                "{name} {shape:?}\n{:#?}",
                said(&planned)
            );
            assert_eq!(wrong(&entries, &planned), [""; 0], "{name} {shape:?}");
        }
    }
}

#[test]
fn what_stands_beside_a_credential_is_still_told() {
    let ws = |user: &str| {
        format!(
            "<Envelope><Header><Security><UsernameToken><Username>{user}</Username><Password>hidden</Password>\
             <Nonce>hidden</Nonce></UsernameToken><Timestamp><Created>hidden</Created></Timestamp></Security></Header>\
             <Body><Get><id>1</id></Get></Body></Envelope>"
        )
    };
    let graphql = |field: &str| {
        format!(
            r#"{{"query": "mutation($password: String!) {{ {field}(password: $password) {{ token }} }}",
                "variables": {{"password": "hidden"}}}}"#
        )
    };
    let many = |last: &str| {
        let fields: String = (0..80).map(|i| format!("\"f{i}\": {i}, ")).collect();
        format!("{{\"city\": \"{last}\", {fields}\"password\": \"hidden\"}}")
    };
    for (one, two) in [
        (ws("ada"), ws("bob")),
        (graphql("login"), graphql("signUp")),
        (many("Lyon"), many("Nice")),
        (
            r#"{"auth": {"username": "ada", "password": "hidden"}}"#.into(),
            r#"{"auth": {"username": "bob", "password": "hidden"}}"#.into(),
        ),
        (
            "<ResetPassword><ResetPasswordRequest><login>ada</login></ResetPasswordRequest></ResetPassword>".into(),
            "<ResetPassword><ResetPasswordRequest><login>bob</login></ResetPasswordRequest></ResetPassword>".into(),
        ),
        (
            "<req xmlns='urn:acme:token'><id>1</id></req>".into(),
            "<req xmlns='urn:acme:token'><id>2</id></req>".into(),
        ),
        (
            r#"{"ticket": {"id": "0123456789abcdef0123456789abcdef"}}"#.into(),
            r#"{"ticket": {"id": "1123456789abcdef0123456789abcdef"}}"#.into(),
        ),
        (
            "forgotPassword=true&password=hidden".into(),
            "forgotPassword=false&password=hidden".into(),
        ),
        (
            "credentials[username]=ada&credentials[value]=hidden".into(),
            "credentials[username]=bob&credentials[value]=hidden".into(),
        ),
    ] {
        let entries = posts(&[(&one, "1"), (&two, "2")]);
        let planned = plan_of(&entries);
        assert_eq!(
            (planned.changed, wrong(&entries, &planned)),
            (0, vec![]),
            "{one}"
        );
        assert!(!written(&planned).contains("hidden"), "{one}");
    }
}

#[test]
fn what_the_fields_of_a_body_do_not_say_is_asked_for_too() {
    let long = |c: &str| c.repeat(300);
    let envelope = |ids: &str| {
        format!("<e:Envelope xmlns:e='u'><e:Body><Get>{ids}</Get></e:Body></e:Envelope>")
    };
    let wide = |last: usize| {
        let fields: Vec<String> = (0..40)
            .map(|i| format!("\"f{i}\": {}", i / 39 * last))
            .collect();
        format!("{{{}}}", fields.join(", "))
    };
    // A request recorded alone, then one that differs by what no field said.
    for (recorded, other) in [
        ("ping".to_string(), "pong".to_string()),
        ("<Get id='1'/>".into(), "<Get id='2'/>".into()),
        (
            "<r><id>1</id><id>2</id></r>".into(),
            "<r><id>1</id><id>3</id></r>".into(),
        ),
        (
            envelope("<id>1</id><id>2</id>"),
            envelope("<id>1</id><id>3</id>"),
        ),
        (
            format!("<r><t>{}</t></r>", long("a")),
            format!("<r><t>{}</t></r>", long("b")),
        ),
        (
            format!(r#"{{"query": "{}"}}"#, long("a")),
            format!(r#"{{"query": "{}"}}"#, long("b")),
        ),
        (r#"{"a": 1, "a": 2}"#.into(), r#"{"a": 1, "a": 3}"#.into()),
        (wide(1), wide(2)),
        ("a=1&a=2".into(), "a=1&a=3".into()),
    ] {
        let planned = plan_of(&posts(&[(&recorded, "x")]));
        let rules: Vec<Rule> = planned.rules.iter().map(|r| r.rule.clone()).collect();
        let taken = |body: &str| {
            MatchEngine::first_match(&rules, &posts(&[(body, "")])[0].request()).is_some()
        };
        assert!(taken(&recorded), "{recorded}");
        assert!(!taken(&other), "{other} taken by {:?}", said(&planned));
        assert_eq!(planned.partly_asked, 0);
    }
    // What says nothing does not have the body compared: the names of a vocabulary, the numbers of the elements.
    for read in [
        r#"{"a": 1, "b": null, "c": []}"#,
        "<r xmlns='u' xmlns:x='v' x:id='1'><a>1</a></r>",
        "<e:Envelope xmlns:e='u'><e:Header><To role='x'>h</To></e:Header><e:Body><Op/></e:Body></e:Envelope>",
    ] {
        let rules = said(&plan_of(&posts(&[(read, "x")])));
        assert!(!rules[0].contains("body="), "{rules:?}");
    }
    // Beside a credential, it cannot be asked for: said.
    let form = |city: &str| {
        format!(
            "--b\r\nContent-Disposition: form-data; name=\"csrf_token\"\r\n\r\nhidden\r\n--b\r\n{city}\r\n--b--"
        )
    };
    for (body, partly) in [
        (form("Lyon"), 1),
        (r#"{"token": "hidden", "id": 1}"#.into(), 0),
        ("<r><token>hidden</token><id>1</id><id>2</id></r>".into(), 1),
    ] {
        let planned = plan_of(&posts(&[(&body, "x")]));
        assert_eq!(planned.partly_asked, partly, "{body}");
        assert!(!written(&planned).contains("hidden"), "{body}");
    }
}

#[test]
fn a_code_that_buys_a_token_is_not_written() {
    let code = "a1b2c3d4e5f6a7b8c9d0";
    for form in [
        "grant_type=authorization_code",
        "client_id=shop",
        "session_state=1",
    ] {
        let body = format!("{form}&code={code}");
        assert!(
            !written(&plan_of(&posts(&[(&body, "x")]))).contains(code),
            "{form}"
        );
    }
    let alone = format!("lang=fr&code={code}");
    assert!(written(&plan_of(&posts(&[(&alone, "x")]))).contains(code));
    let card = r#"{"card": {"number": "4242424242424242", "exp": "12"}}"#;
    assert!(!written(&plan_of(&posts(&[(card, "x")]))).contains("4242"));
}

#[test]
fn a_value_of_the_form_of_a_credential_is_not_written_under_any_name() {
    // In parts, so that no scanner of secrets takes this file for one.
    let jwt = [
        "eyJhbGciOiJIUzI1NiJ9",
        "eyJzdWIiOiJoaWRkZW4ifQ",
        "c2lnbmF0dXJl",
    ]
    .join(".");
    for value in [
        "Bearer hidden0123456789abcdef",
        "Basic YWRhOmhpZGRlbg==",
        jwt.as_str(),
        "https://ada:hidden@backend.example/x",
        "-----BEGIN PRIVATE KEY----- hidden",
        "https://h/cb?code=1&access_token=hidden",
    ] {
        let encoded: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
        let entries = [
            entry(0, "GET", &format!("/s?note={encoded}"), "", "0"),
            entry(1, "POST", "/s", &format!("{{\"note\": \"{value}\"}}"), "1"),
            entry(
                2,
                "POST",
                "/s",
                &format!("{{\"note\": \"{value}\", \"a\": 1}}"),
                "2",
            ),
            entry(3, "POST", "/s", value, "3"),
        ];
        let written = written(&plan_of(&entries));
        assert!(!written.contains(value), "{written}");
    }
}

#[test]
fn a_path_is_written_literally() {
    let entries = gets(&[
        ("/a/{id}", "1"),
        ("/a/*", "2"),
        ("/a/:id", "3"),
        ("/a/b%20c", "4"),
        ("/a/7", "5"),
        ("", "6"),
        ("/", "6"),
        ("/%7Bid%7D/", "7"),
    ]);
    let planned = plan_of(&entries);
    assert_eq!(wrong(&entries, &planned), [""; 0]);
    let paths: BTreeSet<_> = planned
        .rules
        .iter()
        .filter_map(|r| r.rule.sub_path.clone())
        .collect();
    let expected = [
        "/",
        "/%7Bid%7D",
        "/a/%2A",
        "/a/%3Aid",
        "/a/%7Bid%7D",
        "/a/7",
        "/a/b%20c",
    ];
    assert_eq!(paths, expected.map(String::from).into());
}

#[test]
fn what_no_rule_can_tell_gets_the_last_answer_and_is_counted() {
    let mut entries = posts(&[("a", "x"), ("b", "y")]);
    for entry in &mut entries {
        // Not UTF-8: no condition reads it.
        Arc::get_mut(entry).unwrap().body.push(0xff);
    }
    let planned = plan_of(&entries);
    assert_eq!(
        (said(&planned), planned.changed),
        (vec![" -> y".to_string()], 1)
    );
}

#[test]
fn a_saved_rule_has_a_name_of_its_own_and_a_rule_that_would_never_answer_is_left_out() {
    let mut service: Service = crate::server::test_support::mock_service("s", "mine");
    service.rules[0].name = "get /a".into();
    service.rules[0].sub_path = Some("/b".into());
    let planned = plan_of(&gets(&[("/a?x=1", "1"), ("/a?x=2", "2"), ("/b", "3")]));
    let kept: Vec<RecordedRule> = uncovered(&service, &Default::default(), &planned)
        .into_iter()
        .cloned()
        .collect();
    assert_eq!(kept.len(), 2);
    let saved = add_to(&mut service, &kept, false);
    assert_eq!((saved.rules_added, saved.rules_removed), (2, 0));
    let names = |s: &Service| s.rules.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&service), ["get /a", "GET /a #2", "GET /a #3"]);
    crate::server::validation::validate_service(&service).unwrap();
    let saved = add_to(&mut service, &kept, true);
    assert_eq!((saved.rules_added, saved.rules_removed), (2, 3));
    assert_eq!(names(&service), ["GET /a", "GET /a #2"]);
    assert_eq!(service.wsdl_mode, WsdlMode::Auto);
}

#[test]
fn a_recorded_wsdl_is_answered_by_its_rule() {
    let mut service = crate::server::test_support::mock_service("s", "mine");
    let planned = plan_of(&gets(&[("/ws?WSDL", "<definitions/>")]));
    add_to(&mut service, &planned.rules, true);
    assert_eq!(service.wsdl_mode, WsdlMode::Mock);
}

#[test]
fn a_rule_for_a_wsdl_always_asks_for_it() {
    // More parameters than a rule asks for, all before `wsdl`; and one of a name of its own in each request.
    let many: String = (0..30).map(|i| format!("a{i}=1&")).collect();
    let wsdl = plan_of(&gets(&[(&format!("/x?{many}wsdl"), "w")]));
    let differing = plan_of(&gets(&[
        (&format!("/x?{many}wsdl&v=1"), "w"),
        (&format!("/x?{}wsdl&v=2", many.replace("=1", "=2")), "x"),
    ]));
    for rule in wsdl.rules.iter().chain(&differing.rules) {
        let conditions = &rule.rule.conditions.all_of;
        assert_eq!(conditions.len(), MAX_CONDITIONS);
        assert!(conditions.contains(&Condition {
            source: ConditionSource::QueryParam("wsdl".into()),
            operator: Operator::Eq(String::new()),
        }));
    }
    let targets: Vec<(String, String)> = (0..40)
        .map(|i| (format!("/x?p{i}=1"), i.to_string()))
        .collect();
    let entries = gets(
        &targets
            .iter()
            .map(|(t, a)| (t.as_str(), a.as_str()))
            .collect::<Vec<_>>(),
    );
    let planned = plan_of(&entries);
    assert_eq!((planned.changed, wrong(&entries, &planned)), (0, vec![]));
}

/// A recording of few paths, names and values, so that its requests often differ by one field.
fn any_recording() -> impl Strategy<Value = Vec<Arc<Entry>>> {
    let value = prop::sample::select(vec!["1", "2", "a", "", "a b", "é", "<&\"", "{{x}}"]);
    let name = prop::sample::select(vec!["p", "q", "id", "ts", "n.x"]);
    let pairs = prop::collection::btree_map(name, value, 0..4);
    let body = (0..7u8, pairs.clone()).prop_map(|(kind, pairs)| {
        let xml: String = pairs
            .iter()
            .map(|(k, v)| {
                format!(
                    "<{k}>{}</{k}>",
                    v.replace('&', "&amp;").replace('<', "&lt;")
                )
            })
            .collect();
        match kind {
            0 | 1 => String::new(),
            2 => serde_json::to_string(&pairs).unwrap(),
            3 => serde_json::json!({ "in": pairs, "none": null }).to_string(),
            4 => format!(
                "<e:Envelope xmlns:e=\"u\"><e:Body><Op{0}>{xml}</Op{0}></e:Body></e:Envelope>",
                pairs.len() % 2
            ),
            5 => format!("<doc>{xml}</doc>"),
            _ => url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(&pairs)
                .finish(),
        }
    });
    let path = prop::sample::select(vec!["", "/", "/a", "/a/{id}", "/a/b", "/b"]);
    // The backend: an answer that depends on the path and on some of the fields, never on the others.
    let call = (path, pairs, body, prop::sample::select(vec!["GET", "POST"]));
    (prop::collection::vec(call, 1..24), 0..5u8, 1..4usize).prop_map(|(calls, by, answers)| {
        let mut entries: Vec<Arc<Entry>> = Vec::new();
        let mut seen: HashMap<[u8; 32], usize> = HashMap::new();
        for (i, (path, query, body, method)) in calls.into_iter().enumerate() {
            let decides = match by {
                0 => String::new(),
                1 => format!("{:?}", query.get("q")),
                2 => format!("{:?}{:?}", query.get("q"), query.get("p")),
                3 => body.clone(),
                _ => format!("{query:?}{body}"),
            };
            let sum: usize = decides.bytes().map(usize::from).sum();
            let query = url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(&query)
                .finish();
            let answer = format!("{} {}", path.trim_end_matches('/'), sum % answers);
            let entry = entry(i as u64, method, &format!("{path}?{query}"), &body, &answer);
            // As `RecordingState::keep` does: one entry per request, the last one.
            match seen.get(&entry.digest()) {
                Some(&at) => entries[at] = entry,
                None => {
                    seen.insert(entry.digest(), entries.len());
                    entries.push(entry);
                }
            }
        }
        entries
    })
}

#[test]
fn every_recorded_request_gets_its_answer_back() {
    let mut runner = proptest::test_runner::TestRunner::new(crate::test_seed::config(
        1_500,
        0x7265_636f_7264_0001,
    ));
    let left_out = std::cell::Cell::new(0);
    runner
        .run(&any_recording(), |entries| {
            let planned = plan_of(&entries);
            let wrong = wrong(&entries, &planned);
            prop_assert!(wrong.is_empty(), "{:?}\n{:#?}", wrong, said(&planned));
            prop_assert_eq!(planned.changed, 0);
            prop_assert!(planned.rules.len() <= entries.len());
            let calls: usize = planned.rules.iter().map(|r| r.calls).sum();
            prop_assert_eq!(calls, entries.len());
            if planned.rules.len() < entries.len() {
                left_out.set(left_out.get() + 1);
            }
            Ok(())
        })
        .unwrap();
    // The recordings where a field was left out: without them, only the exact rules would be judged.
    assert!(left_out.get() > 150, "{}", left_out.get());
}

#[test]
fn paths_that_differ_by_a_person_get_one_rule_the_last_answer_and_are_counted() {
    let planned = plan_of(&gets(&[
        ("/clients/zed@x.fr", "1"),
        ("/clients/new", "form"),
        ("/clients/ann@x.fr", "2"),
        ("/clients/bob@x.fr/orders", "3"),
        ("/files/zed@x.fr.pdf~old", "4"),
        ("/files/list", "5"),
    ]));
    let paths: Vec<_> = planned
        .rules
        .iter()
        .map(|r| (r.rule.sub_path.clone().unwrap(), literal(&r.rule), r.calls))
        .collect();
    let of = |path: &str, answer, calls| (path.to_string(), answer, calls);
    assert_eq!(
        paths,
        [
            of("/clients/new", "form", 1),
            of("/files/list", "5", 1),
            of("/clients/{email}", "2", 2),
            of("/clients/{email}/orders", "3", 1),
            of("/files/{value}", "4", 1),
        ]
    );
    assert_eq!(planned.changed, 1);
}

#[test]
fn a_search_for_a_person_leaves_the_other_searches_alone() {
    let entries = gets(&[
        ("/me", "{\"lastName\":\"Durandeau\"}"),
        ("/s?q=Durandeau", "a"),
        ("/s?q=chair", "b"),
        ("/s?q=table", "c"),
        ("/s?q=zed@x.fr", "d"),
        ("/s?0671829314=1&q=1", "e"),
    ]);
    let planned = plan_of(&entries);
    let written = written(&planned);
    assert!(
        !written.contains("Durandeau")
            && !written.contains("zed@")
            && !written.contains("0671829314")
    );
    let rules: Vec<Rule> = planned.rules.iter().map(|r| r.rule.clone()).collect();
    for entry in &entries[1..] {
        let request = entry.request();
        let (rule, _) = MatchEngine::first_match(&rules, &request).unwrap();
        assert_eq!(literal(rule), entry.answer);
    }
}

/// Requests told apart by the kind of the personal value they hold: a condition on one kind never takes another.
#[test]
fn each_kind_of_personal_value_gets_its_own_answer() {
    // One value of each kind, in two forms for those that have several.
    let sets = [
        ("4539578763621486", "255081416802538"),
        ("378282246310005", "12345678Z"),
    ];
    for (card, national) in sets {
        let values = [
            "0612345678",
            card,
            national,
            "FR7630006000011234567890189",
            "zed@corp.fr",
            "mailto:zed@corp.fr",
            "plain",
        ];
        for place in ["/s?q=", "/c/", "/c/x?a=1&number="] {
            for turn in 0..values.len() {
                let calls: Vec<(String, String)> = (0..values.len())
                    .map(|i| (i + turn) % values.len())
                    .map(|i| (format!("{place}{}", values[i]), format!("answer {i}")))
                    .collect();
                let calls: Vec<(&str, &str)> = calls
                    .iter()
                    .map(|(a, b)| (a.as_str(), b.as_str()))
                    .collect();
                let entries = gets(&calls);
                let planned = plan_of(&entries);
                assert_eq!(planned.changed, 0, "{:?}", said(&planned));
                assert!(
                    wrong(&entries, &planned).is_empty(),
                    "{:?}",
                    wrong(&entries, &planned)
                );
            }
        }
    }
}

/// The name of a field may be a personal value: no condition is written on it, and the panel counts the request.
#[test]
fn a_name_that_is_an_address_is_written_nowhere() {
    for entries in [
        posts(&[(r#"{"zed@corp.fr":"admin"}"#, "x")]),
        posts(&[(r#"{"by":{"zed@corp.fr":{"role":"admin"}}}"#, "x")]),
        posts(&[("zed%40corp.fr=1&b=2", "x")]),
        gets(&[("/x?zed%40corp.fr=1", "x")]),
        gets(&[("/x?by[zed@corp.fr]=1", "x")]),
    ] {
        let planned = plan_of(&entries);
        let written = serde_json::to_string(&planned.rules[0].rule).unwrap();
        assert!(!written.contains("zed@corp.fr"), "{written}");
        assert_eq!(planned.partly_asked, 1, "{written}");
    }
}

/// A rule of the service that answers in one state only leaves the others to the recording.
#[test]
fn a_rule_of_one_state_covers_no_recorded_one() {
    let planned = plan_of(&gets(&[("/last", "ok"), ("/last", "ok")]));
    for (state, kept) in [
        (serde_json::json!({"only_in": "start", "go_to": "moved"}), 1),
        (serde_json::json!({"go_to": "moved"}), 0),
    ] {
        let own: Rule = serde_json::from_value(serde_json::json!({
            "name": "once", "method": "GET", "sub_path": null, "action": "mock", "script": null, "state": state,
            "conditions": {"all_of": [], "any_of": []},
            "response": {"status": 200, "headers": [], "body": []}
        }))
        .unwrap();
        let service = Service {
            rules: vec![own],
            ..crate::server::test_support::mock_service("s", "")
        };
        assert_eq!(
            uncovered(&service, &Default::default(), &planned).len(),
            kept
        );
    }
}
