use calamo::{templates, Templates};
use rondine::http::RawResponse;
use rondine::prelude::*;

static TEMPLATES: Templates = templates!("../../templates");

/// `x-memory-bytes` is all of the Worker's WASM memory, which never shrinks.
#[endpoint(POST "/render/{template}")]
pub async fn render(ctx: Ctx, Path(template): Path<String>, Json(data): Json<serde_json::Value>) -> ApiResult<RawResponse> {
    let res = match calamo::render_with(&ctx, &TEMPLATES, &template, &data).await {
        Ok(pdf) => RawResponse::new(StatusCode::OK).with_header("content-type", "application/pdf").with_body(pdf),
        Err(e) => RawResponse::text(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()),
    };
    #[cfg(target_arch = "wasm32")]
    let res = res.with_header("x-memory-bytes", &(core::arch::wasm32::memory_size(0) * 65536).to_string());
    Ok(res)
}

/// The same work with a fixed date, to compare the bytes with a native render.
#[endpoint(POST "/fixed/{template}")]
pub async fn fixed(_ctx: Ctx, Path(template): Path<String>, Json(data): Json<serde_json::Value>) -> ApiResult<RawResponse> {
    Ok(match calamo::render(&TEMPLATES, &template, &data, Timestamp::from_millis(1_798_416_000_000)) {
        Ok(pdf) => RawResponse::new(StatusCode::OK).with_header("content-type", "application/pdf").with_body(pdf),
        Err(e) => RawResponse::text(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()),
    })
}

/// Without Typst: how long a request takes when there is nothing to do.
#[endpoint(GET "/empty")]
pub async fn empty(_ctx: Ctx) -> ApiResult<&'static str> {
    Ok("ok")
}

pub fn app() -> App {
    App::new("calamo-step0").bucket::<calamo::FontFiles>().endpoint(render).endpoint(fixed).endpoint(empty)
}

rondine_cloudflare::entry!(app);
