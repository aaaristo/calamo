//! Calamo as a private Rondine app that other apps call.

use crate::uploads::{self, VersionParam};
use crate::{render_json_with, FontFiles, RenderError, Templates};
use rondine::app::EndpointDef;
use rondine::prelude::*;
use sha2::{Digest, Sha256};
use std::future::Future;
use std::time::Duration;
use time::OffsetDateTime;

/// Largest PDF in an answer; larger ones need a [`Link`]. On AWS an answer has up to 6 MB as
/// base64, which leaves 4.5 MB for the file.
pub const MAX_DIRECT_BYTES: usize = 4_500_000;

/// Variable of the environment: how many days saved documents are kept, or `forever`. 7 if not set.
pub const KEEP_DAYS: &str = "CALAMO_KEEP_DAYS";

/// Rendering a long document can take a while. Callers wait 10 seconds unless they ask for more.
const TIMEOUT: Duration = Duration::from_secs(120);
const DEFAULT_LINK: Duration = Duration::from_secs(15 * 60);
const MAX_LINK: Duration = rondine::limits::MAX_PRESIGN_EXPIRY;
const PDF: &str = "application/pdf";

/// A saved document, as the service describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub template: String,
    pub id: String,
    /// Size of the PDF in bytes.
    pub size: u64,
    pub created_at: Timestamp,
    /// When it's deleted; never if missing.
    pub expires_at: Option<Timestamp>,
    /// The version of the uploaded template it was made with. Missing for a built-in template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
}

/// A temporary address of a saved document. Everyone who has it can download the PDF.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub url: String,
    pub expires_at: Timestamp,
}

#[derive(Bucket)]
#[bucket(name = "calamo-files")]
struct Files;

/// What is known about a document. Written once its rendering has ended.
#[derive(Debug, Clone, Serialize, Deserialize, Entity)]
#[entity(table = "calamo-documents", partition_key = id, sort_key = template, ttl = expires_at, replicate = none)]
struct Record {
    id: String,
    template: String,
    /// Of the JSON it was made from, to tell a repeated call from a different document.
    digest: String,
    created_at: Timestamp,
    expires_at: Option<Timestamp>,
    /// Of the uploaded template it was made with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<u32>,
    outcome: Outcome,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Saved { file: String, size: u64 },
    Failed { error: String },
}

/// A Rondine app that renders `templates` for other apps. Deploy it as a private one
/// (`Env::new().private()`): it lets in every caller, and leaves it to the cloud to check them.
///
/// | Request | Answer |
/// |---|---|
/// | `POST /render/{template}` | The PDF, up to [`MAX_DIRECT_BYTES`] |
/// | `PUT /documents/{template}/{id}` | Saves the PDF and answers with a [`Document`] |
/// | `GET /documents/{template}/{id}` | The saved PDF, up to [`MAX_DIRECT_BYTES`] |
/// | `GET /documents/{template}/{id}/link?seconds=900` | A [`Link`] to it |
/// | `DELETE /documents/{template}/{id}` | Deletes it |
///
/// The body of `POST` and `PUT` is the data of the template. The caller chooses the `id`. Repeating
/// a `PUT` changes nothing, so it can be sent with `.send_later()`:
///
/// ```ignore
/// let pdf = ctx.app("pdf").post("/render/invoice").json(&invoice).await?.error_for_status()?.body;
///
/// ctx.app("pdf").put("/documents/invoice/2026-0042").json(&invoice).send_later().await?;
/// ```
pub fn service(name: &'static str, templates: &'static Templates) -> App {
    build(Service {
        name,
        templates,
        uploads: false,
    })
}

/// A ready Rondine app with the name `calamo` and no built-in templates: the apps that call it
/// upload them while it runs. Add it to a project as a private app, and declare the call with
/// `App::new("shop").calls("calamo")`.
///
/// Besides the requests of [`service`]:
///
/// | Request | Answer |
/// |---|---|
/// | `PUT /templates/{name}` | Creates or replaces the template from [`TemplateFiles`](crate::TemplateFiles), and answers with a [`Template`](crate::Template). `422` with Typst's error if it doesn't render with its `data.json` |
/// | `GET /templates/{name}` | The [`Template`](crate::Template) and its files. `?version=3` for an older one |
/// | `GET /templates` | A page of [`TemplateSummary`](crate::TemplateSummary). `?prefix=shop.` and `?cursor=` |
/// | `DELETE /templates/{name}` | Deletes all its versions |
///
/// `POST /render/{template}` and `PUT /documents/{template}/{id}` take `?version=3`, and a render
/// answers with the header `calamo-version`.
///
/// **All apps that call it share the templates and the documents.** Each can read, replace and
/// delete all of them, so agree on names, such as `shop.invoice`.
///
/// ```ignore
/// let files = TemplateFiles::new().file("main.typ", main).file("data.json", sample);
/// ctx.app("calamo").put("/templates/shop.invoice").json(&files).await?.error_for_status()?;
/// let pdf = ctx.app("calamo").post("/render/shop.invoice").json(&invoice).await?.error_for_status()?.body;
/// ```
pub fn app() -> App {
    static NONE: Templates = Templates::new(&[]);
    build(Service {
        name: "calamo",
        templates: &NONE,
        uploads: true,
    })
}

#[derive(Clone, Copy)]
struct Service {
    name: &'static str,
    templates: &'static Templates,
    /// Whether callers can upload templates.
    uploads: bool,
}

/// The header of a rendered PDF with the version of the uploaded template.
const VERSION_HEADER: &str = "calamo-version";

fn build(service: Service) -> App {
    let templates = service.templates;
    let mut app = App::new(service.name)
        .var_or(KEEP_DAYS, "7")
        .table::<Record>()
        .bucket::<Files>()
        .bucket::<FontFiles>()
        .schedule(calamo_delete_expired);
    if service.uploads {
        app = app
            .var_or(uploads::RENDER_SECONDS, "10")
            .table::<uploads::Stored>()
            .bucket::<uploads::Bundles>()
            .endpoints(vec![
                endpoint(
                    Method::PUT,
                    "/templates/{name}",
                    "put_template",
                    move |ctx, req| async move { uploads::put(templates, ctx, req).await },
                ),
                endpoint(
                    Method::GET,
                    "/templates/{name}",
                    "get_template",
                    |ctx, req| async move { uploads::get(ctx, req).await },
                ),
                endpoint(
                    Method::GET,
                    "/templates",
                    "list_templates",
                    |ctx, req| async move { uploads::list(ctx, req).await },
                ),
                endpoint(
                    Method::DELETE,
                    "/templates/{name}",
                    "delete_template",
                    |ctx, req| async move { uploads::delete(ctx, req).await },
                ),
            ]);
    }
    app.endpoints(vec![
        endpoint(
            Method::POST,
            "/render/{template}",
            "render",
            move |ctx, req| async move { render(service, ctx, req).await },
        ),
        endpoint(
            Method::PUT,
            "/documents/{template}/{id}",
            "save",
            move |ctx, req| async move { save(service, ctx, req).await },
        ),
        endpoint(
            Method::GET,
            "/documents/{template}/{id}",
            "get",
            |ctx, req| async move { get(ctx, req).await },
        ),
        endpoint(
            Method::GET,
            "/documents/{template}/{id}/link",
            "link",
            |ctx, req| async move { link(ctx, req).await },
        ),
        endpoint(
            Method::DELETE,
            "/documents/{template}/{id}",
            "delete",
            |ctx, req| async move { delete(ctx, req).await },
        ),
    ])
}

/// `#[endpoint]` makes functions without state, and these need the templates.
fn endpoint<F, Fut>(
    method: Method,
    path: &'static str,
    name: &'static str,
    handler: F,
) -> EndpointDef
where
    F: Fn(Ctx, RawRequest) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ApiResult<RawResponse>> + Send + 'static,
{
    EndpointDef::new(method, path, name, move |ctx, req| {
        let answer = handler(ctx, req);
        Box::pin(async move { answer.await.unwrap_or_else(|e| e.into_response()) })
    })
    .timeout(TIMEOUT)
}

impl From<RenderError> for ApiError {
    fn from(e: RenderError) -> Self {
        let status = match e {
            RenderError::UnknownTemplate(_) => StatusCode::NOT_FOUND,
            RenderError::Data(_) => StatusCode::BAD_REQUEST,
            RenderError::TooMuchData { .. } => StatusCode::PAYLOAD_TOO_LARGE,
            RenderError::Font(_) => StatusCode::SERVICE_UNAVAILABLE,
            RenderError::TooManyPages { .. }
            | RenderError::TooManyFonts { .. }
            | RenderError::TooSlow { .. }
            | RenderError::Template(_) => StatusCode::UNPROCESSABLE_ENTITY,
        };
        ApiError::new(status, e.to_string())
    }
}

impl Service {
    /// The PDF, and the version of the template if it is an uploaded one. Built-in templates come first.
    async fn render(
        &self,
        ctx: &Ctx,
        template: &str,
        req: &RawRequest,
        json: Vec<u8>,
        now: Timestamp,
    ) -> ApiResult<Result<(Bytes, Option<u32>), RenderError>> {
        if !self.uploads || self.templates.names().any(|n| n == template) {
            let rendered = render_json_with(ctx, self.templates, template, json, now).await;
            return Ok(rendered.map(|(pdf, _)| (pdf, None)));
        }
        let name = uploads::name(template, "template")?;
        let asked: VersionParam = uploads::query(req)?;
        let Some((files, version)) = uploads::load(ctx, &name, asked.version).await? else {
            return Ok(Err(RenderError::UnknownTemplate(name)));
        };
        let rendered = uploads::render(ctx, self.templates, &name, files, json).await?;
        Ok(rendered.map(|(pdf, _)| (pdf, Some(version))))
    }
}

async fn render(service: Service, ctx: Ctx, req: RawRequest) -> ApiResult<RawResponse> {
    let template = req.param("template").unwrap_or_default();
    let (pdf, version) = service
        .render(&ctx, template, &req, json(&req)?, ctx.now())
        .await??;
    if pdf.len() > MAX_DIRECT_BYTES {
        return Err(too_large(
            pdf.len() as u64,
            "save it with PUT /documents/{template}/{id} and ask for a link",
        ));
    }
    let answer = pdf_response(pdf);
    Ok(match version {
        Some(version) => answer.with_header(VERSION_HEADER, &version.to_string()),
        None => answer,
    })
}

async fn save(service: Service, ctx: Ctx, req: RawRequest) -> ApiResult<RawResponse> {
    let (template, id) = names(&req)?;
    let json = json(&req)?;
    let digest: String = Sha256::digest(&json)
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect();
    let records = ctx.table::<Record>();
    let earlier = records.get(&Record::key(&id, &template)).await?;
    if let Some(record) = &earlier {
        if let Some(answer) = repeated(record, &digest)? {
            return Ok(answer);
        }
    }

    let now = ctx.now();
    let expires_at = keep(&ctx)?.map(|time| now + time);
    let record = |version, outcome| Record {
        id: id.clone(),
        template: template.clone(),
        digest: digest.clone(),
        created_at: now,
        expires_at,
        version,
        outcome,
    };
    let rendered = service.render(&ctx, &template, &req, json, now).await?;
    let (record, failure) = match rendered {
        Ok((pdf, version)) => {
            // The digest keeps two different documents apart that are saved under one ID at the same time.
            let file = format!("{}/{template}/{id}/{digest}.pdf", folder(expires_at));
            let size = pdf.len() as u64;
            ctx.bucket::<Files>()
                .put(&file, pdf)
                .content_type(PDF)
                .await?;
            (record(version, Outcome::Saved { file, size }), None)
        }
        // Not the document's fault: nothing to remember.
        Err(e @ (RenderError::UnknownTemplate(_) | RenderError::Font(_))) => return Err(e.into()),
        Err(e) => (
            record(
                None,
                Outcome::Failed {
                    error: e.to_string(),
                },
            ),
            Some(e),
        ),
    };

    let written = match earlier {
        Some(mut doc) => {
            *doc = record.clone();
            records.replace(&doc).await
        }
        None => records.insert(&record).await,
    };
    match written {
        Ok(_) => {}
        Err(e)
            if matches!(
                e.kind(),
                rondine::ErrorKind::Conflict | rondine::ErrorKind::PreconditionFailed
            ) =>
        {
            // Another call for the same ID was faster.
            let winner = records.get(&Record::key(&id, &template)).await?;
            let answer = winner.as_ref().map(|w| repeated(w, &digest));
            if let (Some(Err(_)), Outcome::Saved { file, .. }) = (&answer, &record.outcome) {
                ctx.bucket::<Files>().delete(file).await?;
            }
            return match answer.transpose()?.flatten() {
                Some(answer) => Ok(answer),
                None => Err(ApiError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "the document changed at the same time, try again",
                )),
            };
        }
        Err(e) => return Err(e.into()),
    }
    match failure {
        Some(e) => Err(e.into()),
        None => Ok(RawResponse::json(StatusCode::CREATED, &describe(&record))),
    }
}

/// The answer to a `PUT` for a document that exists. `None`: it failed before, so it may be tried again.
fn repeated(record: &Record, digest: &str) -> ApiResult<Option<RawResponse>> {
    match &record.outcome {
        Outcome::Failed { .. } => Ok(None),
        Outcome::Saved { .. } if record.digest == digest => {
            Ok(Some(RawResponse::json(StatusCode::OK, &describe(record))))
        }
        Outcome::Saved { .. } => Err(ApiError::conflict(
            "there is already a document with this ID, made from other data",
        )),
    }
}

fn describe(record: &Record) -> Document {
    let size = match record.outcome {
        Outcome::Saved { size, .. } => size,
        Outcome::Failed { .. } => 0,
    };
    Document {
        template: record.template.clone(),
        id: record.id.clone(),
        size,
        created_at: record.created_at,
        expires_at: record.expires_at,
        version: record.version,
    }
}

async fn get(ctx: Ctx, req: RawRequest) -> ApiResult<RawResponse> {
    let (file, size) = saved(&ctx, &req).await?;
    if size > MAX_DIRECT_BYTES as u64 {
        return Err(too_large(
            size,
            "ask for a link with GET /documents/{template}/{id}/link",
        ));
    }
    Ok(pdf_response(ctx.bucket::<Files>().get(file).await?.bytes))
}

async fn link(ctx: Ctx, req: RawRequest) -> ApiResult<RawResponse> {
    #[derive(Deserialize)]
    struct Params {
        seconds: Option<u64>,
    }
    let Query(params) = query::<Params>(&req)?;
    let time = params.seconds.map_or(DEFAULT_LINK, Duration::from_secs);
    if time.is_zero() || time > MAX_LINK {
        return Err(ApiError::bad_request(format!(
            "`seconds` must be between 1 and {}",
            MAX_LINK.as_secs()
        )));
    }
    let (file, _) = saved(&ctx, &req).await?;
    let expires_at = ctx.now() + time;
    let url = ctx.bucket::<Files>().presign_get(file, time).await?;
    Ok(RawResponse::json(StatusCode::OK, &Link { url, expires_at }))
}

fn query<T: serde::de::DeserializeOwned>(req: &RawRequest) -> ApiResult<Query<T>> {
    serde_urlencoded::from_str(req.query.as_deref().unwrap_or_default())
        .map(Query)
        .map_err(|e| ApiError::bad_request(e.to_string()))
}

async fn delete(ctx: Ctx, req: RawRequest) -> ApiResult<RawResponse> {
    let (template, id) = names(&req)?;
    let key = Record::key(&id, &template);
    if let Some(record) = ctx.table::<Record>().get(&key).await? {
        // The file first: if this stops halfway, deleting again finishes it.
        if let Outcome::Saved { file, .. } = &record.outcome {
            ctx.bucket::<Files>().delete(file).await?;
        }
        ctx.table::<Record>().delete(&key).await?;
    }
    Ok(RawResponse::new(StatusCode::NO_CONTENT))
}

/// The file of a saved document and its size.
async fn saved(ctx: &Ctx, req: &RawRequest) -> ApiResult<(String, u64)> {
    let (template, id) = names(req)?;
    match ctx
        .table::<Record>()
        .get(&Record::key(&id, &template))
        .await?
        .map(|r| r.into_inner().outcome)
    {
        Some(Outcome::Saved { file, size }) => Ok((file, size)),
        Some(Outcome::Failed { error }) => {
            Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, error))
        }
        None => Err(ApiError::not_found(
            "there is no such document, or it isn't ready yet",
        )),
    }
}

/// Files are in folders by the day they expire, so this only looks at those it deletes. The table
/// deletes its records by itself. Every region has its own files.
#[schedule(cron = "30 2 * * *", run = every_region)]
async fn calamo_delete_expired(ctx: Ctx, tick: Tick) -> Result<()> {
    let files = ctx.bucket::<Files>();
    let today = folder(Some(ctx.now()));
    let mut cursor = None;
    loop {
        let page = files.list("", cursor).await?;
        for file in page.items {
            // In order of the day; `forever` comes after all of them.
            if file.key.as_str() >= today.as_str() {
                return Ok(());
            }
            files.delete(file.key).await?;
        }
        cursor = page.cursor;
        // The next run goes on from here.
        if cursor.is_none() || tick.time_left(ctx.now()) < Duration::from_secs(60) {
            return Ok(());
        }
    }
}

fn folder(expires_at: Option<Timestamp>) -> String {
    match expires_at
        .and_then(|t| OffsetDateTime::from_unix_timestamp(t.as_millis().div_euclid(1000)).ok())
    {
        Some(day) => format!(
            "{:04}-{:02}-{:02}",
            day.year(),
            u8::from(day.month()),
            day.day()
        ),
        None => "forever".to_owned(),
    }
}

/// How long documents are kept; `None` is forever.
fn keep(ctx: &Ctx) -> ApiResult<Option<Duration>> {
    let days = ctx.var(KEEP_DAYS).unwrap_or_else(|| "7".to_owned());
    match days.parse::<u32>() {
        _ if days == "forever" => Ok(None),
        Ok(n @ 1..=36_500) => Ok(Some(Duration::from_secs(u64::from(n) * 24 * 3600))),
        _ => Err(Error::internal(format!(
            "{KEEP_DAYS} must be a number of days or `forever`, not {days:?}"
        ))
        .into()),
    }
}

fn json(req: &RawRequest) -> ApiResult<Vec<u8>> {
    serde_json::from_slice::<serde::de::IgnoredAny>(&req.body)
        .map_err(|e| ApiError::bad_request(format!("the data isn't valid JSON: {e}")))?;
    Ok(req.body.to_vec())
}

/// The template and ID in the path. Both become part of file names.
fn names(req: &RawRequest) -> ApiResult<(String, String)> {
    let name = |param: &str| {
        let value = req.param(param).unwrap_or_default();
        let valid = (1..=128).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && !value.bytes().all(|b| b == b'.');
        if valid {
            Ok(value.to_owned())
        } else {
            Err(ApiError::bad_request(format!(
                "`{param}` must have 1 to 128 letters, digits, `-`, `_` or `.`"
            )))
        }
    };
    Ok((name("template")?, name("id")?))
}

fn pdf_response(pdf: Bytes) -> RawResponse {
    RawResponse::new(StatusCode::OK)
        .with_header("content-type", PDF)
        .with_body(pdf)
}

fn too_large(size: u64, instead: &str) -> ApiError {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        format!("the PDF has {size} bytes, too many for an answer: {instead}"),
    )
}
