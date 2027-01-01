//! Through both apps of the project.

use rondine::prelude::*;
use rondine_local::LocalRuntime;
use serde_json::json;

#[tokio::test]
async fn the_template_changes_while_the_store_runs() {
    let calamo = LocalRuntime::builder(calamo_app::app())
        .in_memory()
        .build()
        .unwrap();
    let store = LocalRuntime::builder(store::app())
        .in_memory()
        .called_app("calamo", calamo)
        .build()
        .unwrap();
    let put = |main: &str| store.call(RawRequest::put("/template").json(&json!({ "main": main })));
    let invoice = || {
        let data = json!({ "number": "2027-0042", "customer": "Grace Hopper" });
        store.call(RawRequest::post("/invoices").json(&data))
    };

    assert_eq!(invoice().await.status, StatusCode::NOT_FOUND);
    let main = "#let data = json(\"data.json\")\n= Invoice #data.number\n#data.customer";
    assert_eq!(put(main).await.status, StatusCode::CREATED);
    let first = invoice().await;
    assert_eq!(first.status, StatusCode::OK);
    let first = first.body.collect().await.unwrap();
    assert!(first.starts_with(b"%PDF-"));

    let broken = put("= Invoice\n#custmer").await;
    assert_eq!(broken.status, StatusCode::UNPROCESSABLE_ENTITY);
    let reason = broken.body.collect().await.unwrap();
    let reason = String::from_utf8_lossy(&reason);
    assert!(reason.contains("store.invoice/main.typ:2:"), "{reason}");

    let other = "#let data = json(\"data.json\")\n= Rechnung #data.number";
    assert_eq!(put(other).await.status, StatusCode::CREATED);
    assert_ne!(invoice().await.body.collect().await.unwrap(), first);
}
