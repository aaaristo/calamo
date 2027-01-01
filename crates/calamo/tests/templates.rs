//! `calamo::app()`: other apps upload templates while it runs, and render them.

use calamo::{Document, Template, TemplateFiles, TemplateSummary};
use rondine::prelude::*;
use rondine_local::LocalRuntime;
use serde_json::{json, Value};

const MAIN: &str = "#let data = json(\"data.json\")\n= Invoice #data.number\n";
const PNG: &[u8] = include_bytes!("pictures/invoice-1.png");

struct Apps {
    shop: LocalRuntime,
    billing: LocalRuntime,
}

/// Two apps that call one Calamo, which waits `seconds` for a render.
fn start(seconds: &str) -> Apps {
    let now = Timestamp::from_millis(1_798_416_000_000); // 2026-12-28T00:00:00Z
    let calamo = LocalRuntime::builder(calamo::app())
        .in_memory()
        .manual_clock(now)
        .var(calamo::RENDER_SECONDS, seconds)
        .build()
        .unwrap();
    let caller = |name: &'static str| {
        LocalRuntime::builder(App::new(name).calls("calamo"))
            .in_memory()
            .manual_clock(now)
            .called_app("calamo", calamo.clone())
            .build()
            .unwrap()
    };
    Apps {
        shop: caller("shop"),
        billing: caller("billing"),
    }
}

fn files(main: &str) -> TemplateFiles {
    TemplateFiles::new()
        .file("main.typ", main)
        .file("data.json", r#"{ "number": "2027-0001" }"#)
}

async fn put(app: &LocalRuntime, path: &str, body: &impl serde::Serialize) -> FetchResponse {
    app.ctx().app("calamo").put(path).json(body).await.unwrap()
}

async fn get(app: &LocalRuntime, path: &str) -> FetchResponse {
    app.ctx().app("calamo").get(path).await.unwrap()
}

async fn delete(app: &LocalRuntime, path: &str) -> StatusCode {
    app.ctx().app("calamo").delete(path).await.unwrap().status
}

async fn render(app: &LocalRuntime, path: &str, data: &Value) -> FetchResponse {
    let call = app.ctx().app("calamo").post(path).json(data);
    call.await.unwrap()
}

fn is_pdf(res: &FetchResponse) -> bool {
    res.status == StatusCode::OK && res.body.starts_with(b"%PDF-")
}

#[tokio::test]
async fn create_and_replace() {
    let apps = start("10");
    let shop = &apps.shop;
    let data = json!({ "number": "2027-0042" });
    assert_eq!(
        render(shop, "/render/invoice", &data).await.status,
        StatusCode::NOT_FOUND
    );

    let created = put(shop, "/templates/invoice", &files(MAIN)).await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let first: Template = created.json().unwrap();
    assert_eq!((first.name.as_str(), first.version), ("invoice", 1));
    assert_eq!(first.versions.len(), 1);
    let pdf = render(shop, "/render/invoice", &data).await;
    assert!(is_pdf(&pdf), "{}", pdf.text());
    assert_eq!(pdf.header_str("calamo-version"), Some("1"));

    // the same files again change nothing, so a `PUT` can be repeated
    let again = put(shop, "/templates/invoice", &files(MAIN)).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json::<Template>().unwrap(), first);

    let other = MAIN.replace("Invoice", "Rechnung");
    let replaced = put(shop, "/templates/invoice", &files(&other)).await;
    assert_eq!(replaced.status, StatusCode::CREATED);
    let second: Template = replaced.json().unwrap();
    assert_eq!(second.version, 2);
    let versions: Vec<u32> = second.versions.iter().map(|v| v.version).collect();
    assert_eq!(versions, [2, 1], "newest first");

    let new = render(shop, "/render/invoice", &data).await;
    assert_eq!(new.header_str("calamo-version"), Some("2"));
    assert_ne!(new.body, pdf.body);
    // the old version is kept, and still renders the same
    let old = render(shop, "/render/invoice?version=1", &data).await;
    assert_eq!(old.header_str("calamo-version"), Some("1"));
    assert_eq!(old.body, pdf.body);
    assert_eq!(
        render(shop, "/render/invoice?version=3", &data)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // reading gives back what was sent
    let read: Value = get(shop, "/templates/invoice").await.json().unwrap();
    assert_eq!(read["version"], 2);
    assert_eq!(read["files"]["main.typ"], other.as_str());
    let read: Value = get(shop, "/templates/invoice?version=1")
        .await
        .json()
        .unwrap();
    assert_eq!(read["version"], 1);
    assert_eq!(read["files"]["main.typ"], MAIN);
    assert_eq!(
        get(shop, "/templates/invoice?version=7").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn images_travel_as_base64() {
    let apps = start("10");
    let main = "#image(\"img/page.png\", width: 2cm)\n#image(\"logo.svg\", width: 2cm)\n#json(\"data.json\").number";
    let upload = files(main).file("img/page.png", PNG).file(
        "logo.svg",
        include_bytes!("../../../templates/invoice/logo.svg"),
    );
    let sent = serde_json::to_value(&upload).unwrap();
    assert!(sent["files"]["img/page.png"]["base64"].is_string());
    assert!(sent["files"]["logo.svg"].is_string(), "text stays readable");
    let created = put(&apps.shop, "/templates/pictures", &upload).await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    assert!(is_pdf(
        &render(&apps.shop, "/render/pictures", &json!({ "number": "1" })).await
    ));
    let read: TemplateFiles = get(&apps.shop, "/templates/pictures").await.json().unwrap();
    assert_eq!(read, upload);
}

#[tokio::test]
async fn list_and_delete() {
    let apps = start("10");
    let shop = &apps.shop;
    for name in ["shop.invoice", "shop.letter", "billing.invoice"] {
        let res = put(shop, &format!("/templates/{name}"), &files(MAIN)).await;
        assert_eq!(res.status, StatusCode::CREATED);
    }
    put(shop, "/templates/shop.letter", &files("= Letter")).await;
    let names = |page: Page<TemplateSummary>| -> Vec<(String, u32)> {
        assert_eq!(page.cursor, None);
        page.items
            .into_iter()
            .map(|t| (t.name, t.version))
            .collect()
    };
    let all = names(get(shop, "/templates").await.json().unwrap());
    let expected = [
        ("billing.invoice", 1),
        ("shop.invoice", 1),
        ("shop.letter", 2),
    ];
    assert_eq!(all, expected.map(|(n, v)| (n.to_owned(), v)));
    let own = names(get(shop, "/templates?prefix=shop.").await.json().unwrap());
    assert_eq!(own.len(), 2);

    for _ in 0..2 {
        assert_eq!(
            delete(shop, "/templates/shop.letter").await,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(
        get(shop, "/templates/shop.letter").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        render(shop, "/render/shop.letter", &json!({})).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        render(shop, "/render/shop.letter?version=1", &json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let own = names(get(shop, "/templates?prefix=shop.").await.json().unwrap());
    assert_eq!(own, [("shop.invoice".to_owned(), 1)]);

    // the numbers go on, so that a version never means two things
    let back: Template = put(shop, "/templates/shop.letter", &files("= Letter"))
        .await
        .json()
        .unwrap();
    assert_eq!(back.version, 3);
    assert_eq!(back.versions.len(), 1);
}

#[tokio::test]
async fn a_broken_template_is_refused_with_typsts_error() {
    let apps = start("10");
    let shop = &apps.shop;
    let broken = put(shop, "/templates/invoice", &files("= Invoice\n#custmer")).await;
    assert_eq!(broken.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        broken
            .text()
            .contains("invoice/main.typ:2: unknown variable: custmer"),
        "{}",
        broken.text()
    );
    assert_eq!(
        get(shop, "/templates/invoice").await.status,
        StatusCode::NOT_FOUND,
        "nothing is stored"
    );

    // it doesn't fit its own sample data
    let wrong = put(
        shop,
        "/templates/invoice",
        &files("#json(\"data.json\").customer"),
    )
    .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        wrong.text().contains("does not contain key"),
        "{}",
        wrong.text()
    );
    // a warning: Typst would take another font without a word
    let font = put(
        shop,
        "/templates/invoice",
        &files("#set text(font: \"Nope\")\nHello"),
    )
    .await;
    assert_eq!(font.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        font.text().contains("unknown font family"),
        "{}",
        font.text()
    );

    // a good template stays as it is when its replacement is broken
    put(shop, "/templates/invoice", &files(MAIN)).await;
    let broken = put(shop, "/templates/invoice", &files("#custmer")).await;
    assert_eq!(broken.status, StatusCode::UNPROCESSABLE_ENTITY);
    let kept: Template = get(shop, "/templates/invoice").await.json().unwrap();
    assert_eq!((kept.version, kept.versions.len()), (1, 1));
    let pdf = render(shop, "/render/invoice", &json!({ "number": "1" })).await;
    assert!(is_pdf(&pdf));

    // data that doesn't fit an uploaded template
    let missing = render(shop, "/render/invoice", &json!({})).await;
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        missing
            .text()
            .contains("invoice/main.typ:2: dictionary does not contain key"),
        "{}",
        missing.text()
    );
}

/// Nested loops: Typst ends a single `while` by itself, but not these.
const ENDLESS: &str =
    "#for a in range(100000) { for b in range(100000) { for c in range(100000) { } } }\nDone";

#[tokio::test]
async fn a_template_that_never_ends_is_given_up() {
    let apps = start("1");
    let shop = &apps.shop;
    let started = std::time::Instant::now();
    let endless = put(shop, "/templates/endless", &files(ENDLESS)).await;
    assert_eq!(endless.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        endless.text().contains("the render took longer than 1 s"),
        "{}",
        endless.text()
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    assert_eq!(
        get(shop, "/templates/endless").await.status,
        StatusCode::NOT_FOUND,
        "nothing is stored"
    );

    // one that only runs away with certain data gets through the check
    let main = "#let n = json(\"data.json\").number\n#for a in range(n) { for b in range(n) { for c in range(n) { } } }\nDone";
    let sample = TemplateFiles::new()
        .file("main.typ", main)
        .file("data.json", r#"{ "number": 2 }"#);
    let created = put(shop, "/templates/depends", &sample).await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let slow = render(shop, "/render/depends", &json!({ "number": 100000 })).await;
    assert_eq!(slow.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(slow.text().contains("longer than 1 s"), "{}", slow.text());

    // the service goes on, although two renders are still running
    assert!(is_pdf(
        &render(shop, "/render/depends", &json!({ "number": 3 })).await
    ));
    // saved in the background, a render that was given up is remembered as the reason
    let saved = put(shop, "/documents/depends/1", &json!({ "number": 100000 })).await;
    assert_eq!(saved.status, StatusCode::UNPROCESSABLE_ENTITY);
    let asked = get(shop, "/documents/depends/1").await;
    assert_eq!(asked.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(asked.text().contains("longer than 1 s"));
}

#[tokio::test]
async fn two_calling_apps_share_a_template_name() {
    let apps = start("10");
    let data = json!({ "number": "1" });
    let first: Template = put(&apps.shop, "/templates/invoice", &files(MAIN))
        .await
        .json()
        .unwrap();
    // Calamo doesn't know who calls: the other app sees the template, and replaces it
    let seen: Template = get(&apps.billing, "/templates/invoice")
        .await
        .json()
        .unwrap();
    assert_eq!(seen, first);
    let theirs = MAIN.replace("Invoice", "Bill");
    let second: Template = put(&apps.billing, "/templates/invoice", &files(&theirs))
        .await
        .json()
        .unwrap();
    assert_eq!(second.version, 2);
    let pdf = render(&apps.shop, "/render/invoice", &data).await;
    assert_eq!(pdf.header_str("calamo-version"), Some("2"));

    // with the app's name in front, each has its own
    for (app, name) in [
        (&apps.shop, "shop.invoice"),
        (&apps.billing, "billing.invoice"),
    ] {
        let created: Template = put(app, &format!("/templates/{name}"), &files(MAIN))
            .await
            .json()
            .unwrap();
        assert_eq!(created.version, 1);
    }
    let own: Page<TemplateSummary> = get(&apps.billing, "/templates?prefix=billing.")
        .await
        .json()
        .unwrap();
    assert_eq!(own.items.len(), 1);
}

#[tokio::test]
async fn two_uploads_at_the_same_moment() {
    let apps = start("10");
    let (a, b) = (files("= A"), files("= B"));
    for version in [1, 2] {
        // the second round replaces a template that exists
        let (a, b) = if version == 1 {
            (a.clone(), b.clone())
        } else {
            (files("= C"), files("= D"))
        };
        let (x, y) = tokio::join!(
            put(&apps.shop, "/templates/race", &a),
            put(&apps.billing, "/templates/race", &b)
        );
        let mut statuses = [x.status.as_u16(), y.status.as_u16()];
        statuses.sort();
        assert_eq!(statuses, [201, 503]);
        let winner = if x.status == StatusCode::CREATED {
            a
        } else {
            b
        };
        let read = get(&apps.shop, "/templates/race").await;
        assert_eq!(read.json::<Template>().unwrap().version, version);
        assert_eq!(read.json::<TemplateFiles>().unwrap(), winner);
    }
}

#[tokio::test]
async fn a_saved_document_names_its_version() {
    let apps = start("10");
    let shop = &apps.shop;
    let data = json!({ "number": "2027-0042" });
    put(shop, "/templates/invoice", &files(MAIN)).await;
    let saved = put(shop, "/documents/invoice/a", &data).await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.text());
    let a: Document = saved.json().unwrap();
    assert_eq!(a.version, Some(1));
    let pdf = get(shop, "/documents/invoice/a").await.body;

    put(
        shop,
        "/templates/invoice",
        &files(&MAIN.replace("Invoice", "Rechnung")),
    )
    .await;
    // a saved document never changes
    let again = put(shop, "/documents/invoice/a", &data).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json::<Document>().unwrap(), a);
    assert_eq!(get(shop, "/documents/invoice/a").await.body, pdf);

    // new ones use the current version, or the one they ask for
    let b: Document = put(shop, "/documents/invoice/b", &data)
        .await
        .json()
        .unwrap();
    assert_eq!(b.version, Some(2));
    assert_ne!(get(shop, "/documents/invoice/b").await.body, pdf);
    let c: Document = put(shop, "/documents/invoice/c?version=1", &data)
        .await
        .json()
        .unwrap();
    assert_eq!(c.version, Some(1));
    assert_eq!(get(shop, "/documents/invoice/c").await.body, pdf);
    assert_eq!(
        put(shop, "/documents/invoice/d?version=9", &data)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // in the background, as with built-in templates
    let call = shop
        .ctx()
        .app("calamo")
        .put("/documents/invoice/e")
        .json(&data);
    call.send_later().await.unwrap();
    shop.drain().await.unwrap();
    assert!(is_pdf(&get(shop, "/documents/invoice/e").await));
}

#[tokio::test]
async fn old_versions_are_deleted() {
    let apps = start("10");
    let shop = &apps.shop;
    let last = calamo::MAX_VERSIONS as u32 + 2;
    for n in 1..=last {
        let res = put(shop, "/templates/letter", &files(&format!("= Letter {n}"))).await;
        assert_eq!(res.status, StatusCode::CREATED);
    }
    let template: Template = get(shop, "/templates/letter").await.json().unwrap();
    assert_eq!(template.version, last);
    assert_eq!(template.versions.len(), calamo::MAX_VERSIONS);
    assert_eq!(template.versions.last().unwrap().version, 3);
    assert_eq!(
        render(shop, "/render/letter?version=2", &json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert!(is_pdf(
        &render(shop, "/render/letter?version=3", &json!({})).await
    ));
}

#[tokio::test]
async fn limits() {
    let apps = start("10");
    let shop = &apps.shop;
    let status = |upload: TemplateFiles| async move {
        let res = put(shop, "/templates/t", &upload).await;
        (res.status, res.text())
    };

    let mut many = files(MAIN);
    for n in 0..calamo::MAX_TEMPLATE_FILES - 1 {
        many = many.file(format!("f{n}.txt"), "x");
    }
    let (code, text) = status(many).await;
    assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE, "{text}");
    assert!(text.contains("33 files"), "{text}");

    let large = files(MAIN).file("big.txt", "x".repeat(calamo::MAX_TEMPLATE_BYTES));
    let (code, text) = status(large).await;
    assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE, "{text}");

    for path in [
        "../x.typ",
        "/x.typ",
        "a//x.typ",
        "a/../x.typ",
        "x y.typ",
        "",
    ] {
        let (code, text) = status(files(MAIN).file(path, "x")).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{path}: {text}");
    }
    let long = format!("{}.typ", "x".repeat(130));
    assert_eq!(
        status(files(MAIN).file(long, "x")).await.0,
        StatusCode::BAD_REQUEST
    );

    let no_sample = TemplateFiles::new().file("main.typ", MAIN);
    let (code, text) = status(no_sample).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    assert!(text.contains("data.json"), "{text}");
    let no_main = TemplateFiles::new().file("data.json", "{}");
    assert_eq!(status(no_main).await.0, StatusCode::BAD_REQUEST);
    let bad_sample = TemplateFiles::new()
        .file("main.typ", MAIN)
        .file("data.json", "nope");
    assert_eq!(status(bad_sample).await.0, StatusCode::BAD_REQUEST);

    for body in [
        "not json",
        "{}",
        r#"{"files": {"main.typ": {"base64": "%%"}}}"#,
    ] {
        let call = shop.ctx().app("calamo").put("/templates/t").body(body);
        assert_eq!(
            call.await.unwrap().status,
            StatusCode::BAD_REQUEST,
            "{body}"
        );
    }
    assert_eq!(
        put(shop, "/templates/a%2Fb", &files(MAIN)).await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(shop, "/templates/t").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn what_a_template_may_not_do() {
    let apps = start("10");
    let shop = &apps.shop;
    put(
        shop,
        "/templates/other",
        &files(MAIN).file("secret.typ", "#let x = 1"),
    )
    .await;
    let refused = |main: &'static str| async move {
        let res = put(shop, "/templates/t", &files(main)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{main}");
        res.text()
    };

    // files of other templates
    for main in [
        "#import \"../other/secret.typ\": x",
        "#import \"/other/secret.typ\": x",
        "#read(\"../other/main.typ\")",
        "#read(\"secret.typ\")",
    ] {
        let text = refused(main).await;
        assert!(text.contains("t/main.typ:1: "), "{text}");
    }
    // packages: nothing is downloaded
    let text = refused("#import \"@preview/cetz:0.3.0\": canvas").await;
    assert!(text.contains("package not found"), "{text}");
    // plugins
    let plugin = files(MAIN).file("p.wasm", b"\0asm\x01\0\0\0");
    let res = put(shop, "/templates/t", &plugin).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert!(res.text().contains("WebAssembly"), "{}", res.text());

    // its own files, also in folders
    let own = files("#import \"lib/a.typ\": x\n#x").file("lib/a.typ", "#let x = 1");
    assert_eq!(
        put(shop, "/templates/t", &own).await.status,
        StatusCode::CREATED
    );
}

#[test]
fn the_app_is_valid() {
    let app = calamo::app();
    app.validate().unwrap();
    assert_eq!(app.name(), "calamo");
}
