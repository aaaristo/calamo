//! An app that calls the ready app `calamo::app()`. It doesn't need the `calamo` crate, which would
//! bring Typst into its program.
//!
//! A real app would let only its staff change the template: give `put_template` a `User` and check it.

use rondine::prelude::*;
use serde_json::{json, Value};

/// All apps that call the same Calamo share the templates, so the app's name comes first.
const TEMPLATE: &str = "store.invoice";

#[derive(Deserialize)]
struct NewTemplate {
    /// Typst code.
    main: String,
}

/// Replaces the invoice template. Calamo refuses it if it doesn't
/// work with the sample data, and its answer says why.
#[endpoint(PUT "/template")]
async fn put_template(ctx: Ctx, Json(new): Json<NewTemplate>) -> ApiResult<RawResponse> {
    let sample = json!({ "number": "2027-0001", "customer": "Ada Lovelace" });
    let files = json!({ "files": { "main.typ": new.main, "data.json": sample.to_string() } });
    let answer = ctx
        .app("calamo")
        .put(format!("/templates/{TEMPLATE}"))
        .json(&files)
        // the check at upload may take 10 seconds
        .timeout(20.seconds())
        .await?;
    Ok(pass_on(answer))
}

/// The PDF of an invoice, made with the current template.
#[endpoint(POST "/invoices")]
async fn render_invoice(ctx: Ctx, Json(data): Json<Value>) -> ApiResult<RawResponse> {
    let answer = ctx
        .app("calamo")
        .post(format!("/render/{TEMPLATE}"))
        .json(&data)
        .timeout(20.seconds())
        .await?;
    Ok(pass_on(answer))
}

fn pass_on(answer: FetchResponse) -> RawResponse {
    let kind = answer.header_str("content-type").unwrap_or("text/plain");
    RawResponse::new(answer.status)
        .with_header("content-type", kind)
        .with_body(answer.body.clone())
}

pub fn app() -> App {
    App::new("store")
        .calls("calamo")
        .endpoint(put_template)
        .endpoint(render_invoice)
}
