// The collections of a service, judged four ways: by a list that reads the table of the module, on drawn examples and
// calls; by the examples of RFC 7396 for the merge; by requests that come together; and through the real router, by a
// client that creates, reads, changes and deletes.
//
// What this does not see: how much memory an item takes beside its JSON.
use super::*;
use crate::models::MockConfig;
use crate::server::test_support::{auth_disabled, mock_service, serve, temp_data_dir, test_state};
use crate::server::validation::validate_service;
use proptest::prelude::*;
use serde_json::json;

fn service(path: &str, items: Value) -> Service {
    Service {
        rules: Vec::new(),
        collections: vec![serde_json::from_value(json!({"path": path, "items": items})).unwrap()],
        ..mock_service("shop", "")
    }
}

fn no_tables() -> TablesInReach {
    TablesInReach::default()
}

fn held(items: usize) -> Count {
    Count { items, left_out: 0 }
}

fn ask(collections: &Collections, service: &Service, call: (&str, &str, &str)) -> Answer {
    let (method, path, body) = call;
    let call = Call::of(service, method, path, body.as_bytes()).unwrap();
    collections.answer(service, &no_tables(), call, true)
}

fn json_of(answer: &Answer) -> Value {
    answer
        .body
        .as_ref()
        .map_or(Value::Null, |body| serde_json::from_slice(body).unwrap())
}

/// The examples of RFC 7396, appendix A: the original, the patch, the result.
#[test]
fn a_patch_merges_as_the_rfc_says() {
    let examples = json!([
        [{"a": "b"}, {"a": "c"}, {"a": "c"}],
        [{"a": "b"}, {"b": "c"}, {"a": "b", "b": "c"}],
        [{"a": "b"}, {"a": null}, {}],
        [{"a": "b", "b": "c"}, {"a": null}, {"b": "c"}],
        [{"a": ["b"]}, {"a": "c"}, {"a": "c"}],
        [{"a": "c"}, {"a": ["b"]}, {"a": ["b"]}],
        [{"a": {"b": "c"}}, {"a": {"b": "d", "c": null}}, {"a": {"b": "d"}}],
        [{"a": [{"b": "c"}]}, {"a": [1]}, {"a": [1]}],
        [["a", "b"], ["c", "d"], ["c", "d"]],
        [{"a": "b"}, ["c"], ["c"]],
        [{"a": "foo"}, null, null],
        [{"a": "foo"}, "bar", "bar"],
        [{"e": null}, {"a": 1}, {"e": null, "a": 1}],
        [[1, 2], {"a": "b", "c": null}, {"a": "b"}],
        [{}, {"a": {"bb": {"ccc": null}}}, {"a": {"bb": {}}}]
    ]);
    for example in examples.as_array().unwrap() {
        let mut target = example[0].clone();
        merge(&mut target, example[1].clone());
        assert_eq!(target, example[2], "{example}");
    }
}

/// The table of the module, on a list of the items in the order of their creation.
struct Model {
    items: Vec<(String, Value)>,
    /// Every identifier there was, for the next number.
    ever: Vec<Value>,
}

impl Model {
    fn new(examples: &[Value]) -> Self {
        let mut model = Self {
            items: Vec::new(),
            ever: examples
                .iter()
                .filter_map(|e| e.get("id"))
                .cloned()
                .collect(),
        };
        for example in examples {
            // Numbers alone here: a drawn identifier could not be foreseen.
            let mut example = example.clone();
            if example.get("id").is_none() {
                example["id"] = model.next();
            }
            model.add(example);
        }
        model
    }

    fn next(&self) -> Value {
        json!(
            self.ever
                .iter()
                .filter_map(Value::as_u64)
                .max()
                .unwrap_or(0)
                + 1
        )
    }

    fn add(&mut self, item: Value) {
        self.ever.push(item["id"].clone());
        let id = item["id"].to_string().trim_matches('"').to_string();
        self.items.push((id, item));
    }

    fn has_texts(&self) -> bool {
        self.ever.iter().any(Value::is_string)
    }

    /// The status, and the body when there is one that is no error.
    fn call(&mut self, method: &str, id: Option<&str>, body: &Value) -> (u16, Option<Value>) {
        let Some(id) = id else {
            return match (method, body) {
                ("GET", _) => {
                    let all = self.items.iter().map(|(_, item)| item.clone());
                    (200, Some(Value::Array(all.collect())))
                }
                ("POST", Value::Object(_)) => {
                    let mut item = body.clone();
                    if item.get("id").is_none() {
                        item["id"] = self.next();
                    }
                    let id = item["id"].to_string().trim_matches('"').to_string();
                    if self.items.iter().any(|(known, _)| *known == id) {
                        return (409, None);
                    }
                    self.add(item.clone());
                    (201, Some(item))
                }
                ("POST", _) => (400, None),
                _ => (405, None),
            };
        };
        if method == "POST" {
            return (405, None);
        }
        let Some(at) = self.items.iter().position(|(known, _)| known == id) else {
            return (404, None);
        };
        let own = self.items[at].1["id"].clone();
        let mut item = match method {
            "GET" => return (200, Some(self.items[at].1.clone())),
            "DELETE" => {
                self.items.remove(at);
                return (204, None);
            }
            _ if !body.is_object() => return (400, None),
            "PUT" => body.clone(),
            _ => {
                let mut item = self.items[at].1.clone();
                merge(&mut item, body.clone());
                item
            }
        };
        item["id"] = own;
        self.items[at].1 = item.clone();
        (200, Some(item))
    }
}

fn arb_id() -> impl Strategy<Value = Value> {
    prop_oneof![
        4 => (1_u32..6).prop_map(|n| json!(n)),
        1 => prop::sample::select(vec![json!("a b"), json!("é%202"), json!("7")]),
    ]
}

fn arb_item() -> impl Strategy<Value = Value> {
    let name = prop::option::of(prop::sample::select(vec![
        json!("x"),
        json!(null),
        json!({"y": 1}),
    ]));
    (prop::option::weighted(0.4, arb_id()), name).prop_map(|(id, name)| {
        let mut item = json!({});
        for (field, value) in [("id", id), ("name", name)] {
            if let Some(value) = value {
                item[field] = value;
            }
        }
        item
    })
}

fn arb_call() -> impl Strategy<Value = (&'static str, Option<Value>, Value)> {
    (
        prop::sample::select(vec!["GET", "POST", "POST", "PUT", "PATCH", "DELETE"]),
        prop::option::weighted(0.6, arb_id()),
        prop_oneof![8 => arb_item(), 1 => prop::sample::select(vec![json!([1]), json!("x")])],
    )
}

proptest! {
    #![proptest_config(crate::test_seed::config(1024, 0x636f_6c6c_6563_0001))]

    #[test]
    fn each_call_is_answered_as_the_table_says(
        examples in prop::collection::vec(arb_item(), 0..5),
        calls in prop::collection::vec(arb_call(), 1..25),
    ) {
        let mut seen = std::collections::HashSet::new();
        let examples: Vec<Value> = examples
            .into_iter()
            .filter(|e| e.get("id").is_none_or(|id| seen.insert(id_text(id))))
            .collect();
        let mut model = Model::new(&[]);
        let texts = examples.iter().any(|e| e.get("id").is_some_and(Value::is_string));
        // An example without identifier beside a text one is given a UUID, which no model foresees.
        prop_assume!(!texts || examples.iter().all(|e| e.get("id").is_some()));
        model.items = Model::new(&examples).items;
        model.ever = model.items.iter().map(|(_, item)| item["id"].clone()).collect();
        let service = service("/orders/{id}", Value::Array(examples));
        let collections = Collections::default();
        for (method, id, body) in calls {
            let id = id.map(|id| id_text(&id).unwrap());
            let path = id.as_ref().map_or("/orders".to_string(), |id| format!("/orders/{id}"));
            let answer = ask(&collections, &service, (method, &path, &body.to_string()));
            if model.has_texts() && method == "POST" && id.is_none() && body.is_object() && body.get("id").is_none() {
                // A new text of its own.
                let item = json_of(&answer);
                prop_assert_eq!(answer.status, 201);
                prop_assert!(uuid::Uuid::parse_str(item["id"].as_str().unwrap()).is_ok());
                model.add(item);
                continue;
            }
            let (status, said) = model.call(method, id.as_deref(), &body);
            prop_assert_eq!(answer.status.as_u16(), status, "{} {} {}", method, path, body);
            if let Some(said) = said {
                prop_assert_eq!(json_of(&answer), said);
            }
            prop_assert_eq!(collections.counts(&service, &no_tables()), [held(model.items.len())]);
        }
    }
}

#[test]
fn items_created_together_have_each_their_identifier() {
    let service = service("/orders/{id}", json!([{"id": 3}]));
    let collections = Collections::default();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..50 {
                    let made = ask(&collections, &service, ("POST", "/orders", "{}"));
                    assert_eq!(made.status, 201);
                }
            });
        }
    });
    let all = json_of(&ask(&collections, &service, ("GET", "/orders", "")));
    let ids: Vec<u64> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, (3..=403).collect::<Vec<_>>());
}

#[test]
fn a_collection_past_its_bounds_keeps_what_it_has() {
    let service = service("/orders/{id}", json!([]));
    let collections = Collections::default();
    let item = |bytes: usize| json!({"text": "x".repeat(bytes)}).to_string();
    let post = |bytes| ask(&collections, &service, ("POST", "/orders", &item(bytes))).status;
    assert_eq!(post(MAX_ITEM_BYTES), 413);
    for _ in 0..10 {
        assert_eq!(post(MAX_ITEM_BYTES - 100), 201);
    }
    assert_eq!(post(2_000), 507);
    let larger = item(MAX_ITEM_BYTES - 18);
    assert_eq!(
        ask(&collections, &service, ("PUT", "/orders/1", &larger)).status,
        200
    );
    assert_eq!(collections.counts(&service, &no_tables()), [held(10)]);
    assert_eq!(
        ask(&collections, &service, ("DELETE", "/orders/1", "")).status,
        204
    );
    assert_eq!(post(2_000), 201);
    // The count of what is held follows, up to nothing.
    let held = |collections: &Collections| collections.lock().bytes;
    assert!(held(&collections) > 9 * (MAX_ITEM_BYTES - 100));
    collections.reset(&service);
    assert_eq!(held(&collections), 0);
    for _ in 0..MAX_ITEMS {
        assert_eq!(post(1), 201);
    }
    assert_eq!(post(1), 507);
}

/// The bound is that of the item kept, not of the body sent.
#[test]
fn no_item_grows_past_its_bound() {
    let service = service("/orders/{id}", json!([{"id": 1}]));
    let collections = Collections::default();
    let mut statuses = Vec::new();
    for field in ["a", "b", "c"] {
        let body = json!({ field: "x".repeat(MAX_ITEM_BYTES / 2 - 100) }).to_string();
        statuses.push(ask(&collections, &service, ("PATCH", "/orders/1", &body)).status);
    }
    assert_eq!(statuses, [200, 200, 413]);
    // Written again as 1000000000000000.0.
    let longer = format!(r#"{{"n":[{}1]}}"#, "1e15,".repeat(MAX_ITEM_BYTES / 10));
    for (method, path) in [("POST", "/orders"), ("PUT", "/orders/1")] {
        assert_eq!(
            ask(&collections, &service, (method, path, &longer)).status,
            413
        );
    }
    assert!(collections.lock().bytes < MAX_ITEM_BYTES + ITEM_OVERHEAD);
}

/// Clients that ask and do not read hold a bounded memory, whatever they change in between; it is given back.
#[test]
fn answers_that_are_not_read_are_bounded() {
    let half = json!({"text": "x".repeat(MAX_ITEM_BYTES / 2)}).to_string();
    let service = service("/orders/{id}", json!([]));
    let collections = Collections::default();
    for _ in 0..4 {
        assert_eq!(
            ask(&collections, &service, ("POST", "/orders", &half)).status,
            201
        );
    }
    let free = || collections.all.available_permits();
    assert_eq!(free(), MAX_SENT_BYTES);
    // The same list for all of them.
    let same: Vec<_> = (0..200)
        .map(|_| ask(&collections, &service, ("GET", "/orders", "")))
        .collect();
    assert!(same.iter().all(|answer| answer.status == 200));
    assert_eq!(
        MAX_SENT_BYTES - free(),
        same[0].body.as_ref().unwrap().len() + 1
    );
    drop(same);
    assert_eq!(free(), MAX_SENT_BYTES);
    // And the same item.
    let same: Vec<_> = (0..200)
        .map(|_| ask(&collections, &service, ("GET", "/orders/3", "")))
        .collect();
    assert!(same.iter().all(|answer| answer.status == 200));
    assert_eq!(
        MAX_SENT_BYTES - free(),
        same[0].body.as_ref().unwrap().len()
    );
    drop(same);

    let mut waiting = Vec::new();
    let refused = loop {
        let change = ask(&collections, &service, ("PATCH", "/orders/1", r#"{"n":1}"#));
        let list = ask(&collections, &service, ("GET", "/orders", ""));
        if let Some(refused) = [&change, &list].into_iter().find(|a| a.status != 200) {
            break refused.status;
        }
        waiting.extend([change, list]);
    };
    assert_eq!(refused, 503);
    assert!(waiting.len() > 10, "{}", waiting.len());
    // The clients of another service are answered.
    let other = Service {
        name: "other".into(),
        ..service.clone()
    };
    let call = ("POST", "/orders", half.as_str());
    assert_eq!(ask(&collections, &other, call).status, 201);
    // Nothing is changed by a call that is not answered.
    loop {
        let before = collections.counts(&service, &no_tables());
        let made = ask(&collections, &service, ("POST", "/orders", &half));
        if made.status == 503 {
            assert_eq!(collections.counts(&service, &no_tables()), before);
            break;
        }
        waiting.push(made);
    }
    // Nor does a reset, or a change of the service, make room for what is still on its way.
    let late = || Call::of(&service, "POST", "/orders", half.as_bytes()).unwrap();
    assert_eq!(
        collections
            .answer(&service, &no_tables(), late(), false)
            .status,
        503
    );
    collections.reset(&service);
    assert_eq!(ask(&collections, &service, call).status, 503);
    assert_eq!(ask(&collections, &other, call).status, 201);
    drop(waiting);
    assert_eq!(free(), MAX_SENT_BYTES);
    assert_eq!(
        ask(&collections, &service, ("GET", "/orders", "")).status,
        200
    );
    // The bound of a service goes with the last of its answers.
    collections.reset(&service);
    collections.reset(&other);
    assert!(collections.lock().bounds.is_empty());
}

/// The collection itself before an item of another one, and what is no path of a collection.
#[test]
fn a_path_leads_to_one_collection() {
    let mut service = service("/shop/{id}", json!([{"id": "orders"}]));
    service
        .collections
        .push(serde_json::from_value(json!({"path": "/shop/orders/{number}"})).unwrap());
    let act = |method: &str, path: &str| {
        let call = Call::of(&service, method, path, b"{}")?;
        let collection = call.collection().to_string();
        Some((
            collection,
            Collections::default()
                .answer(&service, &no_tables(), call, true)
                .act,
        ))
    };
    let of = |path: &str, act| Some((path.to_string(), act));
    assert_eq!(
        act("GET", "/shop/orders"),
        of("/shop/orders/{number}", Act::Listed)
    );
    assert_eq!(
        act("GET", "/shop/orders/"),
        of("/shop/orders/{number}", Act::Listed)
    );
    assert_eq!(
        act("GET", "/shop/orders/1"),
        of("/shop/orders/{number}", Act::NotFound)
    );
    assert_eq!(act("GET", "/shop"), of("/shop/{id}", Act::Listed));
    assert_eq!(act("GET", "/"), None);
    assert_eq!(act("GET", "/shop/orders/1/2"), None);
    let number = ask(
        &Collections::default(),
        &service,
        ("POST", "/shop/orders", "{}"),
    );
    assert_eq!(json_of(&number), json!({"number": 1}));
}

struct App {
    client: reqwest::Client,
    base: String,
}

impl App {
    async fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (u16, reqwest::header::HeaderMap, Value) {
        let mut request = self
            .client
            .request(method.parse().unwrap(), format!("{}{path}", self.base));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let (status, headers) = (response.status().as_u16(), response.headers().clone());
        (
            status,
            headers,
            response.json().await.unwrap_or(Value::Null),
        )
    }
}

async fn app(service: Service) -> App {
    let data = temp_data_dir("collections");
    let config = MockConfig {
        services: vec![service, mock_service("other", "")],
        groups: vec![],
    };
    let state = test_state(&data, config, auth_disabled()).await;
    App {
        base: serve(crate::server::build_router(state, &data)).await,
        client: reqwest::Client::new(),
    }
}

/// What a client of the real service does, with no rule written.
#[tokio::test]
async fn an_item_is_created_then_read() {
    let mut service = service("/orders/{id}", json!([{"id": 1, "status": "paid"}]));
    service.listen_path = "v1/*".into();
    // A rule answers before the collection.
    service.rules = vec![serde_json::from_value(json!({
        "name": "down", "method": "DELETE", "sub_path": "/orders/{id}", "action": "mock", "script": null,
        "conditions": {"all_of": [], "any_of": []},
        "response": {"status": 503, "headers": [], "body": []}
    })).unwrap()];
    let app = app(service).await;
    let orders = "/shop/v1/orders";
    let (status, headers, made) = app
        .call("POST", orders, Some(json!({"status": "new", "to": "É"})))
        .await;
    assert_eq!(
        (status, &made),
        (201, &json!({"id": 2, "status": "new", "to": "É"}))
    );
    let location = headers["location"].to_str().unwrap();
    assert_eq!(location, "/shop/v1/orders/2");
    let (status, headers, read) = app.call("GET", location, None).await;
    assert_eq!((status, &read), (200, &made));
    assert_eq!(headers["content-type"], "application/json");
    let (_, _, all) = app.call("GET", orders, None).await;
    assert_eq!(all, json!([{"id": 1, "status": "paid"}, made]));
    let (_, _, sent) = app
        .call(
            "PATCH",
            location,
            Some(json!({"status": "sent", "to": null})),
        )
        .await;
    assert_eq!(sent, json!({"id": 2, "status": "sent"}));
    let (status, headers, nothing) = app.call("HEAD", location, None).await;
    assert_eq!((status, nothing), (200, Value::Null));
    assert_eq!(
        headers["content-length"],
        sent.to_string().len().to_string().as_str()
    );
    assert_eq!(app.call("DELETE", location, None).await.0, 503);
    let (status, headers, _) = app.call("PUT", orders, Some(json!({}))).await;
    assert_eq!(
        (status, headers["allow"].to_str().unwrap()),
        (405, "GET, HEAD, POST")
    );
    assert_eq!(app.call("GET", "/shop/v1/customers", None).await.0, 404);

    // The log says what each call did.
    let (_, _, entries) = app.call("GET", "/api/logs?limit=8", None).await;
    let did = |at: usize| (&entries[at]["mode"], &entries[at]["collection"]);
    assert_eq!(
        did(7),
        (
            &json!("collection"),
            &json!({"collection": "/orders/{id}", "act": "Created", "id": "2"})
        )
    );
    assert_eq!(did(1).1["act"], "Refused");
    assert_eq!(did(0).0, "no-rule");

    // The management API counts the items, and puts the examples back.
    let route = "/api/services/shop/collections";
    let (_, _, counts) = app.call("GET", route, None).await;
    assert_eq!(counts, json!([{"path": "/orders/{id}", "count": 2}]));
    let (_, _, counts) = app.call("POST", &format!("{route}/reset"), None).await;
    assert_eq!(counts, json!([{"path": "/orders/{id}", "count": 1}]));
    assert_eq!(app.call("GET", location, None).await.0, 404);

    // An address that ends with a slash before the path: two slashes at its start would name a host.
    let (_, headers, _) = app
        .call("POST", "//shop/v1/orders", Some(json!({"id": 9})))
        .await;
    assert_eq!(headers["location"], "/shop/v1/orders/9");
    assert_eq!(app.call("GET", "/shop/v1/orders/9", None).await.0, 200);
}

/// A client may write its path in UTF-8 as it is, without `%C3%A9`: the item made is announced at that path.
#[tokio::test]
async fn an_item_made_under_an_accented_path_is_announced() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let app = app(service("/commandés/{id}", json!([]))).await;
    let address = app.base.trim_start_matches("http://");
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let request = "POST /shop/commandés HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/json\r\n\
                   content-length: 8\r\nconnection: close\r\n\r\n{\"id\":7}";
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 201 "), "{answer}");
    assert!(
        answer.contains("location: /shop/commandés/7\r\n"),
        "{answer}"
    );
}

/// A change of the service puts its examples back, a change of another one does not; nothing is written to the
/// configuration.
#[tokio::test]
async fn a_changed_service_has_its_examples_again() {
    let app = app(service("/{id}", json!([{"id": "a"}]))).await;
    let (_, _, before) = app.call("GET", "/api/config", None).await;
    let (_, headers, _) = app
        .call("POST", "/shop", Some(json!({"id": "b c%20d"})))
        .await;
    assert_eq!(headers["location"], "/shop/b%20c%2520d");
    assert_eq!(app.call("GET", "/shop/b%20c%2520d", None).await.0, 200);
    assert_eq!(app.call("GET", "/api/config", None).await.2, before);
    for (name, count) in [("other", 2), ("shop", 1)] {
        let route = format!("/api/services/{name}");
        let (_, _, mut service) = app.call("GET", &route, None).await;
        service["fake_data_locale"] = json!("fr-FR");
        assert!(app.call("PUT", &route, Some(service)).await.0 < 300);
        let (_, _, counts) = app
            .call("GET", "/api/services/shop/collections", None)
            .await;
        assert_eq!(counts[0]["count"], count, "{name}");
    }
}

#[tokio::test]
async fn a_collection_that_could_not_answer_is_refused() {
    let app = app(mock_service("shop", "")).await;
    let refused = [
        json!([{"path": "/orders"}]),
        json!([{"path": ""}]),
        json!([{"path": "/orders/*"}]),
        json!([{"path": "/orders/{}"}]),
        json!([{"path": " /orders/{id}"}]),
        json!([{"path": "/a%2Fb/{id}"}]),
        json!([{"path": "/../{id}"}]),
        json!([{"path": "/customers/{customer}/orders/{id}"}]),
        json!([{"path": "/orders/{id}"}, {"path": "orders/{number}/"}]),
        json!([{"path": "/orders/{id}", "items": [{"id": 1}, {"id": "1"}]}]),
        json!([{"path": "/orders/{id}", "items": [{"id": [1]}]}]),
        json!([{"path": "/orders/{id}", "items": [{"id": ""}]}]),
        json!([{"path": "/orders/{id}", "items": [{"id": "a/b"}]}]),
        json!([{"path": "/orders/{id}", "items": [{"id": ".."}]}]),
        json!([{"path": "/orders/{id}", "items": [{"id": 1.5}]}]),
        json!([{"path": "/orders/{id}", "items": [{"text": "x".repeat(MAX_ITEM_BYTES)}]}]),
        json!([{"path": "/orders/{id}", "items": vec![json!({}); MAX_ITEMS + 1]}]),
        json!(
            (0..51)
                .map(|i| json!({"path": format!("/{i}/{{id}}")}))
                .collect::<Vec<_>>()
        ),
    ];
    let mut service = serde_json::to_value(mock_service("new", "")).unwrap();
    service["rules"] = json!([]);
    for collections in refused {
        service["collections"] = collections.clone();
        let (status, _, said) = app
            .call("POST", "/api/services", Some(service.clone()))
            .await;
        assert_eq!(
            status,
            400,
            "{} {said}",
            &collections.to_string()[..collections.to_string().len().min(200)]
        );
    }
    service["collections"] =
        json!([{"path": "/orders/{id}", "items": [{"id": 4}, {"name": "x"}, {"id": null}]}]);
    assert!(app.call("POST", "/api/services", Some(service)).await.0 < 300);
    let (_, _, all) = app.call("GET", "/new/orders", None).await;
    assert_eq!(all, json!([{"id": 4}, {"id": 5, "name": "x"}, {"id": 6}]));
}

/// A table is small and what it starts is not: each item says the names of the columns again.
#[test]
fn a_table_starts_no_more_than_a_collection_holds() {
    use crate::models::Table;
    let start = |columns: &[&str], rows: Vec<Vec<String>>, own: usize, collections: usize| {
        let columns = columns.iter().map(|c| c.to_string()).collect();
        let items = vec![json!({"own": true}); own];
        let one = json!({"path": "/c/{id}", "table": "t", "items": items});
        let all = (0..collections).map(|at| {
            let mut one = one.clone();
            one["path"] = json!(format!("/c{at}/{{id}}"));
            one
        });
        let service = Service {
            tables: vec![Table::new("t", columns, rows)].into(),
            collections: serde_json::from_value(all.collect()).unwrap(),
            ..mock_service("shop", "")
        };
        let tables = TablesInReach::new(&service, None);
        let held = Collections::default();
        let before = held.counts(&service, &tables);
        let call = Call::of(&service, "GET", "/c0", b"").unwrap();
        let listed = held.answer(&service, &tables, call, true);
        assert_eq!(listed.status, 200);
        let counts = held.counts(&service, &tables);
        assert_eq!(
            counts, before,
            "what the page of the service said before the first call"
        );
        let bytes = held.lock().bytes;
        assert!(bytes <= MAX_ALL_BYTES, "{bytes}");
        (counts, listed.body.unwrap().len(), bytes)
    };
    let numbered = |rows: usize| (1..=rows).map(|i| vec![i.to_string()]).collect::<Vec<_>>();
    let long = "x".repeat(20_000);

    let (counts, listed, _) = start(&["id", &long], numbered(10_000), 1, 1);
    assert_eq!(counts[0].items + counts[0].left_out, 10_001);
    assert!((500..530).contains(&counts[0].items), "{counts:?}");
    assert!(listed <= MAX_BYTES + MAX_ITEMS + 1, "{listed}");

    // The items written by hand have their place, whatever the rows take.
    let (counts, ..) = start(&["id"], numbered(9_999), 3, 1);
    let full = Count {
        items: MAX_ITEMS,
        left_out: 2,
    };
    assert_eq!(counts, [full]);

    // An identifier taken, and one that no call could name.
    let rows = ["1", "1", "a/b", "", "2"].map(|id| vec![id.to_string()]);
    let (counts, ..) = start(&["id"], rows.to_vec(), 0, 1);
    let expected = Count {
        items: 3,
        left_out: 2,
    };
    assert_eq!(counts, [expected]);

    // Several collections share what the rows of one service may take, and keep the items written by hand.
    let (counts, _, bytes) = start(&["id", &long], numbered(10_000), 1, 20);
    let most = MAX_START_BYTES + 20 * (ITEM_OVERHEAD + 100);
    assert!((MAX_START_BYTES / 2..=most).contains(&bytes), "{bytes}");
    assert!(counts[0].items > 500, "{counts:?}");
    let last = Count {
        items: 1,
        left_out: 10_000,
    };
    assert_eq!(counts[19], last);
}

/// What a service starts from stays within its bounds, and is said to the last item, whatever the configuration holds:
/// a file written by hand is not checked as one the API takes.
#[test]
fn no_configuration_starts_more_than_the_bounds() {
    use crate::models::Table;
    let start = |field: &str, items: Vec<Value>, collections: usize, held: usize| {
        let all = (0..collections)
            .map(|at| json!({"path": format!("/c{at}/{{{field}}}"), "items": items}));
        let mut collections: Vec<Collection> = serde_json::from_value(all.collect()).unwrap();
        // The table comes last: its rows have the place that all of the items leave.
        collections.push(Collection {
            path: "/rows/{id}".into(),
            table: Some("t".into()),
            items: vec![],
        });
        let rows = vec![vec!["1".to_string()], vec!["2".to_string()]];
        let service = Service {
            tables: vec![Table::new("t", vec!["id".into()], rows)].into(),
            collections,
            ..mock_service("shop", "")
        };
        let accepted = validate_service(&service).is_ok();
        let started = start_of_all(&service, &TablesInReach::new(&service, None), held);
        for (items, collection) in started.iter().zip(&service.collections) {
            let count = Count::from(items);
            let said = collection.items.len() + 2 * usize::from(collection.table.is_some());
            assert_eq!(count.items + count.left_out, said);
            assert!(count.items <= MAX_ITEMS && items.bytes <= MAX_BYTES);
        }
        let weight: usize = started.iter().map(Items::weight).sum();
        assert!(weight <= MAX_START_BYTES, "{weight}");
        (
            accepted,
            started.iter().map(Count::from).collect::<Vec<_>>(),
        )
    };
    let empty = |n: usize| vec![json!({}); n];
    let long = "a".repeat(100_000);

    let (accepted, counts) = start(&long, empty(10_000), 1, 0);
    assert!(!accepted);
    assert!((100..110).contains(&counts[0].items), "{counts:?}");
    let (accepted, counts) = start(&"a".repeat(150), empty(10_000), 1, 0);
    assert!(accepted);
    assert_eq!(counts, [held(10_000), held(2)]);
    // Past what a service may start from, its last items are left out, and the rows first.
    let (_, counts) = start("id", empty(10_000), 8, 0);
    assert_eq!(counts[0], held(10_000));
    assert!(counts[7].left_out > 0, "{counts:?}");
    assert_eq!(counts[8].items, 0);
    // The others hold everything: the items of the configuration are there all the same.
    let (_, counts) = start("id", empty(3), 1, MAX_ALL_BYTES);
    assert_eq!(counts[0], held(3));
    assert_eq!(counts[1].items, 0);
    let (_, counts) = start(
        "id",
        vec![json!({"a": "x".repeat(MAX_ITEM_BYTES)}), json!({})],
        1,
        0,
    );
    assert_eq!((counts[0].items, counts[0].left_out), (1, 1));
}

#[test]
fn an_item_keeps_its_identifier_from_the_rows() {
    use crate::models::Table;
    let rows = ["1", "2"].map(|id| vec![id.to_string()]).to_vec();
    let one = json!([{"path": "/c/{id}", "table": "t", "items": [{"id": 1, "own": true}, {"own": true}]}]);
    let service = Service {
        tables: vec![Table::new("t", vec!["id".into()], rows)].into(),
        collections: serde_json::from_value(one).unwrap(),
        ..mock_service("shop", "")
    };
    let tables = TablesInReach::new(&service, None);
    let held = Collections::default();
    let get = |id: &str| {
        let path = format!("/c/{id}");
        let call = Call::of(&service, "GET", &path, b"").unwrap();
        held.answer(&service, &tables, call, true)
    };
    let body = get("1").body.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"id": 1, "own": true})
    );
    let counts = held.counts(&service, &tables);
    assert_eq!((counts[0].items, counts[0].left_out), (3, 1));
}
