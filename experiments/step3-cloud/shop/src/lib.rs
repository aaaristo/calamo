//! A test caller: passes requests on to the private `pdf` service, so that a script can test it.

use rondine::prelude::*;
use std::time::Duration;

#[derive(Deserialize)]
pub struct Pass {
    method: String,
    path: String,
    data: Option<serde_json::Value>,
    #[serde(default)]
    later: bool,
}

#[endpoint(POST "/pass", timeout = 120)]
pub async fn pass(ctx: Ctx, headers: HeaderMap, Json(req): Json<Pass>) -> ApiResult<RawResponse> {
    let key = ctx.var("TEST_KEY").unwrap_or_default();
    if key.len() < 20
        || headers.get("x-test-key").and_then(|k| k.to_str().ok()) != Some(key.as_str())
    {
        return Err(ApiError::forbidden("wrong key"));
    }
    let method = Method::from_bytes(req.method.as_bytes())
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let mut call = ctx
        .app("pdf")
        .call(method, req.path)
        .timeout(Duration::from_secs(100));
    if let Some(data) = &req.data {
        call = call.json(data);
    }
    if req.later {
        call.send_later().await?;
        return Ok(RawResponse::new(StatusCode::ACCEPTED));
    }
    let answer = call.await?;
    let content_type = answer
        .header_str("content-type")
        .unwrap_or("text/plain")
        .to_owned();
    Ok(RawResponse::new(answer.status)
        .with_header("content-type", &content_type)
        .with_body(answer.body))
}

pub fn app() -> App {
    App::new("shop").var("TEST_KEY").calls("pdf").endpoint(pass)
}
