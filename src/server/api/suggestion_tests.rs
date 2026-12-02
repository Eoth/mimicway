//! Traffic suggestions through the real router and a real proxied backend: calls observed, the suggestions the API
//! returns, then the suggested rules saved and the same calls replayed in mock mode, with no backend left to answer.
use crate::models::{MockConfig, Service};
use crate::server::test_support::{auth_disabled, serve, temp_data_dir, test_state};
use serde_json::{Value, json};

struct App {
    root: String,
    client: reqwest::Client,
}

async fn start(services: Vec<Service>) -> App {
    start_with(services, None).await
}

/// With `allowed_targets`, the proxy connects, and a new target is saved, only within that `PROXY_ALLOWED_TARGETS` list.
async fn start_with(services: Vec<Service>, allowed_targets: Option<&str>) -> App {
    let data_dir = temp_data_dir("suggestions");
    let config = MockConfig {
        services,
        groups: vec![],
    };
    let mut state = test_state(&data_dir, config, auth_disabled()).await;
    if let Some(list) = allowed_targets {
        state.proxy = crate::engine::ProxyClient::restricted(
            crate::engine::AllowedTargets::parse(list).unwrap(),
        );
    }
    App {
        root: serve(crate::server::build_router(state, &data_dir)).await,
        client: reqwest::Client::new(),
    }
}

/// A pure proxy service in front of `target`.
fn proxied(name: &str, listen_path: &str, target: &str) -> Service {
    serde_json::from_value(json!({
        "name": name, "listen_path": listen_path, "real_target_url": target, "is_mocked": false,
        "rewrite_directory_urls": false, "group_name": null, "wsdl_mode": "auto", "rules": []
    }))
    .unwrap()
}

impl App {
    async fn observe(&self, service: &str) {
        let resp = self
            .client
            .post(format!("{}/api/services/{service}/observe", self.root))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::NO_CONTENT);
    }

    /// A management API call (`path` after `/api`) that must succeed.
    async fn api(&self, method: reqwest::Method, path: &str, body: Option<Value>) {
        let mut request = self
            .client
            .request(method, format!("{}/api{path}", self.root));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let resp = request.send().await.unwrap();
        assert!(resp.status().is_success(), "{path}: {}", resp.status());
    }

    /// `GET` on a service URL: the status and the body.
    async fn call(&self, path: &str) -> (u16, String) {
        let resp = self
            .client
            .get(format!("{}{path}", self.root))
            .send()
            .await
            .unwrap();
        (resp.status().as_u16(), resp.text().await.unwrap())
    }

    /// `POST` of `body` on a service URL: the status and the body.
    async fn post(&self, path: &str, body: &str) -> (u16, String) {
        let resp = self
            .client
            .post(format!("{}{path}", self.root))
            .header("content-type", "text/xml")
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        (resp.status().as_u16(), resp.text().await.unwrap())
    }

    async fn suggestions(&self, service: &str) -> Vec<Value> {
        self.client
            .get(format!("{}/api/services/{service}/suggestions", self.root))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    /// Saves `rules` on the service as the rule form would (name given, the rest as suggested), switches it to mock
    /// mode and removes its target: what answers afterwards can only be the rules.
    async fn save_as_mock(&self, service: &str, rules: &[&Value]) {
        let url = format!("{}/api/services/{service}", self.root);
        let mut svc: Value = self
            .client
            .get(&url)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        svc["rules"] = rules
            .iter()
            .enumerate()
            .map(|(i, rule)| {
                json!({
                    "name": format!("suggested-{i}"), "method": rule["method"], "sub_path": rule["sub_path"],
                    "action": "mock", "script": null,
                    "conditions": rule["conditions"],
                    "response": rule["response"],
                })
            })
            .collect();
        svc["is_mocked"] = json!(true);
        svc["real_target_url"] = json!("");
        let resp = self.client.put(&url).json(&svc).send().await.unwrap();
        assert!(resp.status().is_success(), "{}", resp.text().await.unwrap());
    }
}

/// A backend on a free local port, answering with `app`; returns its root URL.
async fn backend(app: axum::Router) -> String {
    serve(app).await
}

#[tokio::test]
async fn a_rule_suggested_under_a_listen_path_matches_the_calls_it_comes_from() {
    // The listen path `/v1/*` takes `/v1` off every call before a rule's sub-path is matched. Observations were keyed by
    // the whole path after the service name, so the suggested rule (`/v1/orders`) never matched the calls it came from.
    let target = backend(axum::Router::new().fallback(|| async { "order list" })).await;
    let app = start(vec![proxied("shop", "/v1/*", &target)]).await;
    app.observe("shop").await;
    for _ in 0..crate::server::suggestion::min_samples() {
        assert_eq!(
            app.call("/shop/v1/orders").await,
            (200, "order list".into())
        );
    }

    let suggestions = app.suggestions("shop").await;
    assert_eq!(suggestions.len(), 1, "{suggestions:?}");
    let rule = &suggestions[0]["rule"];
    assert_eq!(rule["sub_path"], "/orders");

    app.save_as_mock("shop", &[rule]).await;
    assert_eq!(
        app.call("/shop/v1/orders").await,
        (200, "order list".into())
    );
}

/// A proxied service observed through three calls that would give a suggestion.
async fn observed_three_times(app: &App, service: &str) {
    app.observe(service).await;
    for _ in 0..crate::server::suggestion::min_samples() {
        assert_eq!(app.call(&format!("/{service}/orders")).await.0, 200);
    }
    assert_eq!(app.suggestions(service).await.len(), 1);
}

#[tokio::test]
async fn observing_again_starts_from_nothing() {
    // Suggestions read the traffic observed since observation was last turned on.
    let target = backend(axum::Router::new().fallback(|| async { "order list" })).await;
    let app = start(vec![proxied("shop", "", &target)]).await;
    observed_three_times(&app, "shop").await;

    app.api(reqwest::Method::DELETE, "/services/shop/observe", None)
        .await;
    app.observe("shop").await;
    assert!(app.suggestions("shop").await.is_empty());
}

#[tokio::test]
async fn a_service_created_again_does_not_inherit_the_traffic_of_a_deleted_one() {
    // The observed calls outlived their service: a new service of the same name, maybe in front of another backend,
    // was suggested rules from the deleted one's traffic.
    let target = backend(axum::Router::new().fallback(|| async { "order list" })).await;
    let service = proxied("shop", "", &target);
    let app = start(vec![service.clone()]).await;
    observed_three_times(&app, "shop").await;

    app.api(reqwest::Method::DELETE, "/services/shop", None)
        .await;
    app.api(reqwest::Method::POST, "/services", Some(json!(service)))
        .await;
    app.observe("shop").await;
    assert!(app.suggestions("shop").await.is_empty());
}

#[tokio::test]
async fn a_reset_forgets_every_observed_call() {
    let target = backend(axum::Router::new().fallback(|| async { "order list" })).await;
    let service = proxied("shop", "", &target);
    let app = start(vec![service.clone()]).await;
    observed_three_times(&app, "shop").await;

    app.api(reqwest::Method::DELETE, "/config/reset", None)
        .await;
    app.api(reqwest::Method::POST, "/services", Some(json!(service)))
        .await;
    app.observe("shop").await;
    assert!(app.suggestions("shop").await.is_empty());
}

#[tokio::test]
async fn a_directory_called_once_per_name_gives_one_rule_that_answers_any_name() {
    // A service directory: `/service/{hash}/{name}` answers the address of the named service. Each name is called once:
    // no literal path reaches the three samples a suggestion waits for, the route does, and since the answers differ
    // only by the name they repeat, one rule covers every name, including one never observed.
    async fn lookup(
        axum::extract::Path((_hash, name)): axum::extract::Path<(String, String)>,
    ) -> axum::response::Response {
        let body = format!("<lookup><url>http://backend.internal:8080/ws/{name}</url></lookup>");
        ([("content-type", "text/xml")], body).into_response()
    }
    use axum::response::IntoResponse;
    let target =
        backend(axum::Router::new().route("/service/{hash}/{name}", axum::routing::get(lookup)))
            .await;
    let app = start(vec![proxied("directory", "", &target)]).await;
    app.observe("directory").await;
    for name in ["restOrders", "restStock", "restBilling"] {
        let (status, _) = app
            .call(&format!("/directory/service/9f86d081884c7d65/{name}"))
            .await;
        assert_eq!(status, 200);
    }

    let suggestions = app.suggestions("directory").await;
    assert_eq!(suggestions.len(), 1, "{suggestions:?}");
    let s = &suggestions[0];
    assert_eq!(s["outcome"], "Echo");
    assert_eq!(s["sub_path"], "/service/{hash}/{name}");
    assert_eq!(s["path_count"], 3);
    assert_eq!(
        s["rule"]["echo"],
        json!({"type": "PathParam", "key": "name"})
    );

    app.save_as_mock("directory", &[&s["rule"]]).await;
    assert_eq!(
        app.call("/directory/service/0123456789abcdef/restInvoices")
            .await,
        (
            200,
            "<lookup><url>http://backend.internal:8080/ws/restInvoices</url></lookup>".into()
        )
    );
}

#[tokio::test]
async fn a_directory_rule_sends_the_application_to_the_service_in_front_of_the_backend_it_names() {
    // The directory answers the backend's address. Once a proxy service stands in front of that backend, the suggested
    // rule answers Mimicway's address of that service instead, and following it reaches the backend through Mimicway.
    let orders = backend(axum::Router::new().fallback(|| async { "order 1" })).await;
    let body = format!(r#"{{"orders":"{orders}/orders/1"}}"#);
    let directory = backend(axum::Router::new().fallback(move || {
        let body = body.clone();
        async move { body }
    }))
    .await;
    let app = start(vec![proxied("directory", "", &directory)]).await;
    app.observe("directory").await;
    for _ in 0..3 {
        assert_eq!(app.call("/directory/lookup").await.0, 200);
    }

    let linked: Vec<Value> = app
        .client
        .get(format!(
            "{}/api/services/directory/linked-backends",
            app.root
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(linked.len(), 1, "{linked:?}");
    assert_eq!(linked[0]["origin"], json!(orders));
    assert_eq!(linked[0]["served_by"], json!([]));
    assert_eq!(linked[0]["draft"]["real_target_url"], json!(orders));
    assert_eq!(linked[0]["draft"]["name"], json!("backend-127-0-0-1"));

    app.api(
        reqwest::Method::POST,
        "/services",
        Some(serde_json::to_value(proxied("backend-127-0-0-1", "", &orders)).unwrap()),
    )
    .await;
    let suggestions = app.suggestions("directory").await;
    let rule = &suggestions[0]["rule"];
    assert_eq!(
        rule["redirected_to"],
        json!([{ "name": "backend-127-0-0-1", "group_name": null }])
    );

    app.save_as_mock("directory", &[rule]).await;
    let (status, answer) = app.call("/directory/lookup").await;
    assert_eq!(status, 200);
    let mimicway = app.root.trim_start_matches("http://");
    assert_eq!(
        answer,
        format!(r#"{{"orders":"http://{mimicway}/backend-127-0-0-1/orders/1"}}"#)
    );
    assert_eq!(
        app.call("/backend-127-0-0-1/orders/1").await,
        (200, "order 1".to_string())
    );
}

#[tokio::test]
async fn the_services_offered_per_address_are_created_one_by_one_and_a_refused_one_stops_none_of_the_others()
 {
    // A directory names three SOAP addresses on one host. The interface creates the services it offers one request per
    // line, the request of the service form: here one line's target was changed to a host outside the list.
    let soap = backend(
        axum::Router::new().fallback(|uri: axum::http::Uri| async move {
            format!("<served>{}</served>", uri.path())
        }),
    )
    .await;
    let soap = soap.replace("127.0.0.1", "localhost");
    let body = format!(
        "<lookup><url>{soap}/soap/OrderManagement</url><url>{soap}/soap/Inventory</url><url>{soap}/soap/Invoicing</url></lookup>"
    );
    let directory = backend(axum::Router::new().fallback(move || {
        let body = body.clone();
        async move { body }
    }))
    .await;
    let app = start_with(
        vec![proxied("directory", "", &directory)],
        Some("localhost, 127.0.0.1"),
    )
    .await;
    app.observe("directory").await;
    assert_eq!(app.call("/directory/lookup").await.0, 200);

    let linked: Vec<Value> = app
        .client
        .get(format!(
            "{}/api/services/directory/linked-backends",
            app.root
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let drafts = linked[0]["address_drafts"].as_array().unwrap().clone();
    let names: Vec<&str> = drafts.iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["OrderManagement", "Inventory", "Invoicing"]);

    let mut statuses = vec![];
    for (i, draft) in drafts.iter().enumerate() {
        let target = match i {
            1 => "http://10.255.255.1/soap/Inventory".to_string(),
            _ => draft["real_target_url"].as_str().unwrap().to_string(),
        };
        let resp = app
            .client
            .post(format!("{}/api/services", app.root))
            .json(&json!({
                "name": draft["name"], "listen_path": "", "real_target_url": target, "is_mocked": false,
                "group_name": draft["group_name"], "wsdl_mode": "auto", "rules": []
            }))
            .send()
            .await
            .unwrap();
        statuses.push((resp.status().as_u16(), resp.text().await.unwrap()));
    }
    let codes: Vec<u16> = statuses.iter().map(|(code, _)| *code).collect();
    assert_eq!(codes, [201, 400, 201]);
    assert!(
        statuses[1].1.contains(
            "The target host 10.255.255.1 is outside the targets this server may relay to"
        ),
        "{}",
        statuses[1].1
    );
    let services: Vec<Value> = app
        .client
        .get(format!("{}/api/services", app.root))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let mut names: Vec<&str> = services
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["Invoicing", "OrderManagement", "directory"]);
    // A service in front of one address answers like that address, at its own address in Mimicway.
    assert_eq!(
        app.call("/OrderManagement").await,
        (200, "<served>/soap/OrderManagement</served>".to_string())
    );
}

#[tokio::test]
async fn every_service_offered_in_front_of_a_backend_is_created_as_offered() {
    // The server's own checks judge each draft: an ungrouped name cannot be a group's code, in any case.
    let soap = backend(axum::Router::new().fallback(|| async { "ok" })).await;
    let body = format!("<a>{soap}/soap/Billing</a><b>{soap}/soap/orders</b>");
    let directory = backend(axum::Router::new().fallback(move || {
        let body = body.clone();
        async move { body }
    }))
    .await;
    let data_dir = temp_data_dir("suggestions");
    let config: MockConfig = serde_json::from_value(json!({
        "services": [proxied("directory", "", &directory)],
        "groups": [{ "name": "Team", "code": "billing" }],
    }))
    .unwrap();
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let app = App {
        root: serve(crate::server::build_router(state, &data_dir)).await,
        client: reqwest::Client::new(),
    };
    app.observe("directory").await;
    assert_eq!(app.call("/directory/lookup").await.0, 200);

    let linked: Vec<Value> = app
        .client
        .get(format!(
            "{}/api/services/directory/linked-backends",
            app.root
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let drafts: Vec<&Value> = linked[0]["address_drafts"]
        .as_array()
        .unwrap()
        .iter()
        .chain(std::iter::once(&linked[0]["draft"]))
        .collect();
    assert_eq!(drafts.len(), 3, "{linked:?}");
    for draft in drafts {
        let resp = app
            .client
            .post(format!("{}/api/services", app.root))
            .json(&json!({
                "name": draft["name"], "listen_path": "", "real_target_url": draft["real_target_url"],
                "is_mocked": false, "group_name": draft["group_name"], "wsdl_mode": "auto", "rules": []
            }))
            .send()
            .await
            .unwrap();
        let status = resp.status();
        assert_eq!(status, 201, "{draft}: {}", resp.text().await.unwrap());
    }
}

#[tokio::test]
async fn each_operation_of_a_soap_address_keeps_its_own_calls_and_gets_its_suggestion() {
    // Four operations called four times each: sixteen calls to one address, twice what an observed endpoint keeps. Each
    // operation is an endpoint of its own, so none pushes the calls of another out.
    const OPERATIONS: [&str; 4] = ["Book", "Cancel", "GetStatus", "Ping"];
    let target = backend(axum::Router::new().fallback(|body: String| async move {
        let operation = OPERATIONS
            .iter()
            .find(|op| body.contains(&format!(":{op}>")))
            .unwrap();
        format!("<Envelope><Body><{operation}Response/></Body></Envelope>")
    }))
    .await;
    let app = start(vec![proxied("orders", "/*", &target)]).await;
    app.observe("orders").await;
    let envelope = |operation: &str| {
        format!(
            "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" xmlns:o=\"urn:o\"><s:Body>\
             <o:{operation}><o:id>1</o:id></o:{operation}></s:Body></s:Envelope>"
        )
    };
    for operation in OPERATIONS {
        for _ in 0..4 {
            assert_eq!(
                app.post("/orders/ws/OrderService", &envelope(operation))
                    .await
                    .0,
                200
            );
        }
    }

    let suggestions = app.suggestions("orders").await;
    let operations: Vec<&str> = suggestions
        .iter()
        .map(|s| s["operation"].as_str().unwrap_or("none"))
        .collect();
    assert_eq!(operations, OPERATIONS);
    assert!(
        suggestions.iter().all(|s| s["sample_count"] == 4),
        "{suggestions:?}"
    );
    // An operation is beyond what 0.5.0 said: each suggestion is `Rules`, its rules read by `conditions`.
    assert!(
        suggestions.iter().all(|s| s["outcome"] == "Rules"),
        "{suggestions:?}"
    );
    let rules: Vec<&Value> = suggestions
        .iter()
        .flat_map(|s| s["rules"].as_array().unwrap())
        .collect();
    app.save_as_mock("orders", &rules).await;
    for operation in OPERATIONS {
        assert_eq!(
            app.post("/orders/ws/OrderService", &envelope(operation))
                .await,
            (
                200,
                format!("<Envelope><Body><{operation}Response/></Body></Envelope>")
            )
        );
    }
}

// Automatic mode through the API, as a user drives it: a directory observed, the services it names created per address
// through the service form's request, then the mode switched. The application then follows the directory through
// Mimicway to the real SOAP backend; a name no service stands in front of keeps its real address; observation keeps the
// directory's own answer; switching back to manual mode gives the real addresses again.
#[tokio::test]
async fn a_directory_observed_in_automatic_mode_sends_the_application_through_the_services_in_front_of_what_it_names()
 {
    let soap = backend(
        axum::Router::new().fallback(|uri: axum::http::Uri| async move {
            format!("<served>{}</served>", uri.path())
        }),
    )
    .await;
    let soap = soap.replace("127.0.0.1", "localhost");
    let names_at = soap.clone();
    let directory = backend(axum::Router::new().fallback(move |uri: axum::http::Uri| {
        let name = uri
            .path()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string();
        let soap = names_at.clone();
        async move { format!("<lookup><url>{soap}/soap/{name}</url></lookup>") }
    }))
    .await;
    let app = start_with(
        vec![proxied("directory", "", &directory)],
        Some("localhost, 127.0.0.1"),
    )
    .await;
    let address_in = |body: &str| {
        let start = body.find("<url>").unwrap() + "<url>".len();
        body[start..body.find("</url>").unwrap()].to_string()
    };

    app.observe("directory").await;
    for name in ["OrderManagement", "Inventory"] {
        let (status, body) = app.call(&format!("/directory/lookup/{name}")).await;
        assert_eq!(status, 200);
        assert_eq!(
            address_in(&body),
            format!("{soap}/soap/{name}"),
            "manual mode relays as it came"
        );
    }
    let linked: Vec<Value> = app
        .client
        .get(format!(
            "{}/api/services/directory/linked-backends",
            app.root
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    for draft in linked[0]["address_drafts"].as_array().unwrap() {
        app.api(
            reqwest::Method::POST,
            "/services",
            Some(json!({
                "name": draft["name"], "listen_path": "", "real_target_url": draft["real_target_url"],
                "is_mocked": false, "group_name": draft["group_name"], "wsdl_mode": "auto", "rules": []
            })),
        )
        .await;
    }

    let observe = format!("{}/api/services/directory/observe", app.root);
    let resp = app
        .client
        .post(&observe)
        .json(&json!({"mode": "automatic"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::NO_CONTENT);
    let (_, body) = app.call("/directory/lookup/OrderManagement").await;
    let address = address_in(&body);
    assert_eq!(address, format!("{}/OrderManagement", app.root));
    let through = app
        .client
        .get(&address)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let direct = app
        .client
        .get(format!("{soap}/soap/OrderManagement"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(through, direct);
    assert_eq!(through, "<served>/soap/OrderManagement</served>");

    // No service in front of this one: automatic mode creates one, in the directory's group, before the response goes.
    let (_, body) = app.call("/directory/lookup/Invoicing").await;
    assert_eq!(address_in(&body), format!("{}/Invoicing", app.root));
    let created: Value = app
        .client
        .get(format!("{}/api/services/Invoicing", app.root))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(created["real_target_url"], format!("{soap}/soap/Invoicing"));
    assert_eq!(created["is_mocked"], false);
    assert_eq!(
        created["automatic"]["observation"],
        json!({"name": "directory", "group_name": null})
    );

    let calls: Vec<Value> = app
        .client
        .get(format!(
            "{}/api/services/directory/observed-calls",
            app.root
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let detail = |id: &Value| {
        let url = format!("{}/api/services/directory/observed-calls/{id}", app.root);
        let client = app.client.clone();
        async move {
            client
                .get(url)
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap()
        }
    };
    let invoicing = detail(&calls[0]["id"]).await;
    assert_eq!(
        invoicing["response"]["rewrite"],
        json!({"replaced": 1, "left_as_relayed": null})
    );
    let orders = detail(&calls[1]["id"]).await;
    assert_eq!(
        address_in(orders["response"]["body"]["text"].as_str().unwrap()),
        format!("{soap}/soap/OrderManagement"),
        "observation keeps the directory's own answer"
    );
    assert_eq!(
        orders["response"]["rewrite"],
        json!({"replaced": 1, "left_as_relayed": null})
    );
    let manual = detail(&calls[2]["id"]).await;
    assert_eq!(manual["response"]["rewrite"], Value::Null);

    let resp = app.client.post(&observe).send().await.unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::NO_CONTENT);
    let (_, body) = app.call("/directory/lookup/OrderManagement").await;
    assert_eq!(
        address_in(&body),
        format!("{soap}/soap/OrderManagement"),
        "back in manual mode, the relay changes nothing"
    );
}
