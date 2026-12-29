//! Another app calls the service, both ways: waiting for the PDF, and saving it in the background.

use calamo::{Document, Link};
use rondine::prelude::*;
use rondine_local::LocalRuntime;
use serde_json::{json, Value};
use std::time::Duration;

struct Apps {
    shop: LocalRuntime,
    pdf: LocalRuntime,
}

fn start(keep_days: Option<&str>) -> Apps {
    let now = Timestamp::from_millis(1_798_416_000_000); // 2026-12-28T00:00:00Z
    let build = |keep: Option<&str>| {
        let mut b = LocalRuntime::builder(pdf::app())
            .in_memory()
            .manual_clock(now);
        if let Some(days) = keep {
            b = b.var(calamo::KEEP_DAYS, days);
        }
        b.build().unwrap()
    };
    let pdf = build(keep_days);
    let shop = LocalRuntime::builder(App::new("shop").calls("pdf"))
        .in_memory()
        .manual_clock(now)
        .called_app("pdf", pdf.clone())
        .build()
        .unwrap();
    Apps { shop, pdf }
}

fn invoice() -> Value {
    serde_json::from_slice(include_bytes!("../../../templates/invoice/data.json")).unwrap()
}

const PATH: &str = "/documents/invoice/2026-0042";

impl Apps {
    async fn get(&self, path: &str) -> FetchResponse {
        self.shop.ctx().app("pdf").get(path).await.unwrap()
    }
    async fn put(&self, path: &str, data: &Value) -> FetchResponse {
        self.shop
            .ctx()
            .app("pdf")
            .put(path)
            .json(data)
            .await
            .unwrap()
    }
    /// Runs the shop's background work, retries included.
    async fn work(&self) {
        for _ in 0..8 {
            self.shop.drain().await.unwrap();
            self.shop.advance(Duration::from_secs(3600));
        }
    }
    async fn files(&self) -> usize {
        // the bucket is private to the service, so ask the store
        self.pdf
            .ctx()
            .platform()
            .blobs()
            .list("calamo-files", "", None, 100)
            .await
            .unwrap()
            .items
            .len()
    }
}

#[tokio::test]
async fn waiting_for_the_pdf() {
    let apps = start(None);
    let res = apps
        .shop
        .ctx()
        .app("pdf")
        .post("/render/invoice")
        .json(&invoice())
        .await
        .unwrap();
    assert_eq!(
        (res.status, res.header_str("content-type")),
        (StatusCode::OK, Some("application/pdf"))
    );
    let expected = calamo::render(&pdf::TEMPLATES, "invoice", &invoice(), apps.pdf.now()).unwrap();
    assert_eq!(res.body, expected);
    assert_eq!(apps.files().await, 0, "nothing is stored");
}

#[tokio::test]
async fn saving_in_the_background() {
    let apps = start(None);
    apps.shop
        .ctx()
        .app("pdf")
        .put(PATH)
        .json(&invoice())
        .send_later()
        .await
        .unwrap();
    assert_eq!(
        apps.get(PATH).await.status,
        StatusCode::NOT_FOUND,
        "not ready yet"
    );
    apps.work().await;
    let res = apps.get(PATH).await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body.starts_with(b"%PDF-"));

    let link: Link = apps
        .get(&format!("{PATH}/link?seconds=60"))
        .await
        .json()
        .unwrap();
    assert!(link.url.starts_with("http"), "{}", link.url);
    assert_eq!(link.expires_at, apps.pdf.now() + Duration::from_secs(60));
    assert_eq!(
        apps.get(&format!("{PATH}/link?seconds=0")).await.status,
        StatusCode::BAD_REQUEST
    );
    assert!(apps.shop.dead_letters().unwrap().is_empty());
}

#[tokio::test]
async fn saving_twice_changes_nothing() {
    let apps = start(None);
    let first = apps.put(PATH, &invoice()).await;
    assert_eq!(first.status, StatusCode::CREATED);
    let pdf = apps.get(PATH).await.body;
    apps.pdf.advance(Duration::from_secs(3600));

    let again = apps.put(PATH, &invoice()).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(
        again.json::<Document>().unwrap(),
        first.json::<Document>().unwrap()
    );
    let mut other = invoice();
    other["note"] = json!("other");
    assert_eq!(apps.put(PATH, &other).await.status, StatusCode::CONFLICT);
    assert_eq!(apps.get(PATH).await.body, pdf);

    // two at the same moment
    let same = invoice();
    let (a, b) = (
        apps.put("/documents/invoice/race", &same),
        apps.put("/documents/invoice/race", &other),
    );
    let (a, b) = tokio::join!(a, b);
    let mut statuses = [a.status.as_u16(), b.status.as_u16()];
    statuses.sort();
    assert_eq!(statuses, [201, 409]);
    assert_eq!(apps.files().await, 2, "one per document");
}

#[tokio::test]
async fn mistakes_reach_the_caller() {
    let apps = start(None);
    let mut broken = invoice();
    broken.as_object_mut().unwrap().remove("customer");
    let render = apps
        .shop
        .ctx()
        .app("pdf")
        .post("/render/invoice")
        .json(&broken)
        .await
        .unwrap();
    assert_eq!(render.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        render
            .text()
            .contains("invoice/main.typ:45: dictionary does not contain key"),
        "{}",
        render.text()
    );

    // in the background: whoever asks for the document learns why, and the call is a dead letter
    apps.shop
        .ctx()
        .app("pdf")
        .put(PATH)
        .json(&broken)
        .send_later()
        .await
        .unwrap();
    apps.work().await;
    let res = apps.get(PATH).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(res.text().contains("does not contain key"));
    assert_eq!(apps.shop.dead_letters().unwrap().len(), 1);
    // it can be tried again with better data
    assert_eq!(apps.put(PATH, &invoice()).await.status, StatusCode::CREATED);
    assert_eq!(apps.get(PATH).await.status, StatusCode::OK);

    assert_eq!(
        apps.put("/documents/nope/1", &json!({})).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        apps.put("/documents/invoice/a%2Fb", &invoice())
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    let text = apps
        .shop
        .ctx()
        .app("pdf")
        .put(PATH)
        .body("not json")
        .await
        .unwrap();
    assert_eq!(text.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn documents_expire() {
    let apps = start(Some("2"));
    apps.put(PATH, &invoice()).await;
    let day = Duration::from_secs(24 * 3600);
    apps.pdf.advance(day);
    apps.pdf.tick("calamo_delete_expired").await.unwrap();
    assert_eq!(
        (apps.get(PATH).await.status, apps.files().await),
        (StatusCode::OK, 1)
    );
    apps.pdf.advance(day * 2);
    apps.pdf.tick("calamo_delete_expired").await.unwrap();
    assert_eq!(
        (apps.get(PATH).await.status, apps.files().await),
        (StatusCode::NOT_FOUND, 0)
    );

    let apps = start(Some("forever"));
    let saved: Document = apps.put(PATH, &invoice()).await.json().unwrap();
    assert_eq!(saved.expires_at, None);
    apps.pdf.advance(day * 5000);
    apps.pdf.tick("calamo_delete_expired").await.unwrap();
    assert_eq!(apps.get(PATH).await.status, StatusCode::OK);
}

#[tokio::test]
async fn deleting() {
    let apps = start(None);
    apps.put(PATH, &invoice()).await;
    for _ in 0..2 {
        assert_eq!(
            apps.shop
                .ctx()
                .app("pdf")
                .delete(PATH)
                .await
                .unwrap()
                .status,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(
        (apps.get(PATH).await.status, apps.files().await),
        (StatusCode::NOT_FOUND, 0)
    );
}

#[test]
fn the_app_is_valid() {
    pdf::app().validate().unwrap();
}

/// Japanese needs fonts of `templates/fonts/index.json`: this downloads 9 MB. Run it with
/// `cargo test -p pdf -- --ignored`; it prints where the PDF is.
#[tokio::test]
#[ignore = "downloads fonts"]
async fn a_japanese_invoice() {
    let apps = start(None);
    let mut data = invoice();
    data["customer"] = json!({ "name": "株式会社さくら商事", "address": "東京都千代田区丸の内1-2-3\n〒100-0005", "vat": "T1234567890123" });
    data["lines"][0]["name"] = json!("テンプレートのデザイン");
    data["note"] = json!("お支払いの際は請求書番号をご記入ください。");
    let render = || async {
        apps.shop
            .ctx()
            .app("pdf")
            .post("/render/invoice")
            .json(&data)
            .timeout(Duration::from_secs(120))
            .await
            .unwrap()
    };
    let first = render().await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text());
    let started = std::time::Instant::now();
    assert_eq!(render().await.body, first.body);
    let path = std::env::temp_dir().join("calamo-japanese.pdf");
    std::fs::write(&path, &first.body).unwrap();
    println!(
        "{} ({} bytes), again in {:?}",
        path.display(),
        first.body.len(),
        started.elapsed()
    );
}
