use super::*;
use crate::models::MockConfig;
use crate::server::test_support::{
    auth_disabled, mock_service, serve as serve_app, temp_data_dir, test_state,
};

static FILES: FileTable = &[
    (
        "assets/index-abc123.js",
        b"console.log('ui');",
        Some(b"the gzip copy"),
    ),
    ("favicon.svg", b"<svg/>", None),
    (
        "index.html",
        b"<!doctype html><title>Mimicway</title>",
        None,
    ),
];

fn get(path: &str) -> Response {
    get_accepting(path, &[])
}

fn get_accepting(path: &str, accept_encoding: &[&'static str]) -> Response {
    let mut headers = HeaderMap::new();
    for value in accept_encoding {
        headers.append(ACCEPT_ENCODING, HeaderValue::from_static(value));
    }
    serve(FILES, &Method::GET, &path.parse::<Uri>().unwrap(), &headers)
}

fn header(response: &Response, name: axum::http::HeaderName) -> &str {
    response.headers()[name].to_str().unwrap()
}

#[test]
fn static_dir_wins_then_the_embedded_ui_then_the_default_directory() {
    assert!(matches!(
        UiSource::choose(Some("/srv/ui".into()), FILES),
        UiSource::Directory(dir) if dir == std::path::Path::new("/srv/ui")
    ));
    assert!(matches!(UiSource::choose(None, FILES), UiSource::Embedded(files) if files.len() == 3));
    assert!(matches!(
        UiSource::choose(Some("  ".into()), FILES),
        UiSource::Embedded(_)
    ));
    assert!(matches!(
        UiSource::choose(None, &[]),
        UiSource::Directory(dir) if dir == std::path::Path::new("./frontend/dist")
    ));
}

#[test]
fn the_root_gives_index_html_revalidated_on_each_visit() {
    let response = get("/");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, CONTENT_TYPE), "text/html; charset=utf-8");
    assert_eq!(header(&response, CACHE_CONTROL), "no-cache");
}

#[test]
fn fingerprinted_assets_are_cached_for_good() {
    let response = get("/assets/index-abc123.js");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header(&response, CONTENT_TYPE),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        header(&response, CACHE_CONTROL),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(header(&get("/favicon.svg"), CONTENT_TYPE), "image/svg+xml");
}

#[test]
fn only_files_of_the_table_are_served() {
    for path in [
        "/missing.js",
        "/assets/index-abc123.js.gz",
        "/assets/",
        "/../Cargo.toml",
        "/%2e%2e/Cargo.toml",
        "/assets/../index.html",
    ] {
        assert_eq!(get(path).status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn the_gzip_copy_goes_to_the_clients_that_accept_it() {
    let accepting: &[&[&'static str]] = &[
        &["gzip"],
        &["GZIP"],
        &["x-gzip"],
        &["gzip, deflate, br, zstd"],
        &["br;q=1.0, gzip;q=0.001"],
        &["identity ; q=0.5 , gzip ; q=0.3"],
        &["gzip;Q=1"],
        &["*"],
        &["br, *;q=0.1"],
        &["deflate", "gzip"],
    ];
    let refusing: &[&[&'static str]] = &[
        &[],
        &[""],
        &["br"],
        &["identity"],
        &["gzip;q=0"],
        &["gzip;q=0.000, *"],
        &["*, gzip;q=0"],
        &["*;q=0"],
        &["gzipped"],
        &["gzip;q=high"],
        &["gzip;level=9"],
        &["br;gzip"],
    ];
    for (values, compressed) in accepting
        .iter()
        .map(|v| (v, true))
        .chain(refusing.iter().map(|v| (v, false)))
    {
        let response = get_accepting("/assets/index-abc123.js", values);
        assert_eq!(header(&response, VARY), "accept-encoding", "{values:?}");
        assert_eq!(
            header(&response, CONTENT_TYPE),
            "text/javascript; charset=utf-8"
        );
        let encoding = response.headers().get(CONTENT_ENCODING).cloned();
        assert_eq!(encoding.is_some(), compressed, "{values:?}");
        let body = axum::body::to_bytes(response.into_body(), 100)
            .await
            .unwrap();
        let expected: &[u8] = if compressed {
            b"the gzip copy"
        } else {
            b"console.log('ui');"
        };
        assert_eq!(body, expected, "{values:?}");
    }
    let plain = get_accepting("/favicon.svg", &["gzip"]);
    assert!(!plain.headers().contains_key(CONTENT_ENCODING) && !plain.headers().contains_key(VARY));
}

#[test]
fn only_get_and_head_are_answered() {
    let uri: Uri = "/".parse().unwrap();
    assert_eq!(
        serve(FILES, &Method::POST, &uri, &HeaderMap::new()).status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    let head = serve(FILES, &Method::HEAD, &uri, &HeaderMap::new());
    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(header(&head, CONTENT_TYPE), "text/html; charset=utf-8");
}

#[tokio::test]
async fn the_embedded_ui_is_served_with_the_ui_protections_and_leaves_the_rest_alone() {
    let data_dir = temp_data_dir("ui-files");
    let config = MockConfig {
        services: vec![mock_service("orders", "mocked")],
        groups: vec![],
    };
    let state = test_state(&data_dir, config, auth_disabled()).await;
    let root = serve_app(crate::server::build_router_with(
        state,
        UiSource::Embedded(FILES),
        crate::server::browser_guard::BrowserGuard::new(""),
        crate::server::limits::Limits::default(),
    ))
    .await;
    let client = reqwest::Client::new();

    let page = client.get(format!("{root}/")).send().await.unwrap();
    assert_eq!(page.status().as_u16(), 200);
    assert!(page.headers().contains_key("content-security-policy"));
    assert!(
        page.text()
            .await
            .unwrap()
            .contains("<title>Mimicway</title>")
    );

    let health = client
        .get(format!("{root}/api/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(health.status().as_u16(), 200);
    let mocked = client
        .get(format!("{root}/orders/42"))
        .send()
        .await
        .unwrap();
    assert_eq!(mocked.text().await.unwrap(), "mocked");
    let missing = client
        .get(format!("{root}/nothing-here.js"))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status().as_u16(), 404);
}

#[tokio::test]
async fn a_ui_directory_serves_a_file_at_its_exact_path_only_and_revalidates_it() {
    // With `STATIC_DIR`, a file's path followed by a slash names no file: 404, not the file. A file carries an `ETag`
    // that a browser can revalidate.
    let dir = temp_data_dir("ui-dir");
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html>").unwrap();
    std::fs::write(dir.join("assets/app.js"), "console.log('ui');").unwrap();
    let config = MockConfig {
        services: vec![],
        groups: vec![],
    };
    let state = test_state(&dir, config, auth_disabled()).await;
    let root = serve_app(crate::server::build_router_with(
        state,
        UiSource::Directory(dir.clone()),
        crate::server::browser_guard::BrowserGuard::new(""),
        crate::server::limits::Limits::default(),
    ))
    .await;
    let client = reqwest::Client::new();
    let status = |path: &'static str| {
        let client = client.clone();
        let url = format!("{root}{path}");
        async move { client.get(url).send().await.unwrap().status().as_u16() }
    };
    assert_eq!(status("/assets/app.js").await, 200);
    let resp = client
        .get(format!("{root}/assets/app.js"))
        .send()
        .await
        .unwrap();
    let etag = resp.headers()["etag"].clone();
    let again = client
        .get(format!("{root}/assets/app.js"))
        .header("if-none-match", etag)
        .send()
        .await
        .unwrap();
    assert_eq!(again.status().as_u16(), 304);
    assert_eq!(status("/assets/app.js/").await, 404);
    assert_eq!(status("/index.html/").await, 404);
}
