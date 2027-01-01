//! Templates that callers create, read, replace and delete while the service runs (DESIGN.md, 12).

use crate::limit::{self, Ended};
use crate::world::Files;
use crate::{render_files, RenderError, Templates};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use rondine::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// All files of a template together, decoded, at most.
pub const MAX_TEMPLATE_BYTES: usize = 2_000_000;
/// Files in a template, at most.
pub const MAX_TEMPLATE_FILES: usize = 32;
/// Versions kept of a template. Saving one more deletes the oldest.
pub const MAX_VERSIONS: usize = 50;
/// Variable of the environment: how many seconds a render of an uploaded template may take, 1 to 100.
/// 10 if not set. The check at upload has the same limit.
pub const RENDER_SECONDS: &str = "CALAMO_RENDER_SECONDS";

const MAX_PATH_BYTES: usize = 128;
/// Template versions kept in the memory of an instance.
const CACHE_BYTES: usize = 16_000_000;
const PAGE: usize = 100;
/// All templates are in one partition, so that they can be listed.
const KIND: &str = "template";

/// The files of a template, as `PUT /templates/{name}` takes them and `GET` gives them:
/// `{ "files": { "main.typ": "..", "logo.png": { "base64": ".." } } }`.
///
/// `main.typ` and `data.json`, the sample data, are required.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateFiles {
    pub files: BTreeMap<String, TemplateFile>,
}

/// One file: text as it is, anything else as base64.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TemplateFile {
    Text(String),
    Binary { base64: String },
}

impl TemplateFiles {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file. `path` is relative to the template's folder, such as `img/logo.png`.
    pub fn file(mut self, path: impl Into<String>, contents: impl AsRef<[u8]>) -> Self {
        let contents = contents.as_ref();
        let file = match std::str::from_utf8(contents) {
            Ok(text) => TemplateFile::Text(text.to_owned()),
            Err(_) => TemplateFile::Binary {
                base64: STANDARD.encode(contents),
            },
        };
        self.files.insert(path.into(), file);
        self
    }
}

/// A template and its versions, as the service describes it. `version`, `size` and `created_at`
/// are those of the current version, or of the one that was asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    pub version: u32,
    /// Size of all its files in bytes.
    pub size: u64,
    pub created_at: Timestamp,
    /// The kept versions, newest first.
    pub versions: Vec<TemplateVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateVersion {
    pub version: u32,
    pub size: u64,
    pub created_at: Timestamp,
}

/// A template in the list of `GET /templates`, with its current version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateSummary {
    pub name: String,
    pub version: u32,
    pub size: u64,
    pub created_at: Timestamp,
}

#[derive(Serialize)]
struct WithFiles {
    #[serde(flatten)]
    template: Template,
    #[serde(flatten)]
    files: TemplateFiles,
}

#[derive(Bucket)]
#[bucket(name = "calamo-templates")]
pub(crate) struct Bundles;

/// What is known about a template. It stays after a delete, without versions, so that the numbers go on.
#[derive(Debug, Clone, Serialize, Deserialize, Entity)]
#[entity(table = "calamo-templates", partition_key = kind, sort_key = name, replicate = none)]
pub(crate) struct Stored {
    kind: String,
    name: String,
    /// The highest number a version ever had.
    last: u32,
    /// Oldest first; the last one is current.
    versions: Vec<StoredVersion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredVersion {
    version: u32,
    /// Of its files, to notice a repeated `PUT`.
    digest: String,
    size: u64,
    created_at: Timestamp,
    /// In the bucket: all files, as JSON.
    file: String,
}

impl Stored {
    fn find(&self, version: Option<u32>) -> Option<&StoredVersion> {
        match version {
            None => self.versions.last(),
            Some(n) => self.versions.iter().find(|v| v.version == n),
        }
    }

    fn describe(&self, version: &StoredVersion) -> Template {
        Template {
            name: self.name.clone(),
            version: version.version,
            size: version.size,
            created_at: version.created_at,
            versions: self
                .versions
                .iter()
                .rev()
                .map(|v| TemplateVersion {
                    version: v.version,
                    size: v.size,
                    created_at: v.created_at,
                })
                .collect(),
        }
    }
}

fn key(name: &str) -> Key<Stored> {
    Stored::key(&KIND.to_owned(), &name.to_owned())
}

/// A template name, which becomes part of keys and file names.
pub(crate) fn name(value: &str, what: &str) -> ApiResult<String> {
    if part(value) && value.len() <= MAX_PATH_BYTES {
        Ok(value.to_owned())
    } else {
        Err(ApiError::bad_request(format!(
            "`{what}` must have 1 to 128 letters, digits, `-`, `_` or `.`"
        )))
    }
}

fn part(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && !value.bytes().all(|b| b == b'.')
}

fn too_large(message: String) -> ApiError {
    ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, message)
}

/// The files of an upload, decoded and checked, and their size.
fn decode(upload: &TemplateFiles) -> ApiResult<(Files, usize)> {
    if upload.files.len() > MAX_TEMPLATE_FILES {
        return Err(too_large(format!(
            "the template has {} files, and the limit is {MAX_TEMPLATE_FILES}",
            upload.files.len()
        )));
    }
    let mut files = Files::new();
    let mut size = 0;
    for (path, file) in &upload.files {
        if path.len() > MAX_PATH_BYTES || !path.split('/').all(part) {
            return Err(ApiError::bad_request(format!(
                "{path:?}: a path has up to {MAX_PATH_BYTES} bytes, and between `/` letters, digits, `-`, `_` or `.`"
            )));
        }
        if path.to_ascii_lowercase().ends_with(".wasm") {
            return Err(ApiError::bad_request(format!(
                "{path}: uploaded templates can't have WebAssembly plugins"
            )));
        }
        let bytes = match file {
            TemplateFile::Text(text) => text.clone().into_bytes(),
            TemplateFile::Binary { base64 } => STANDARD
                .decode(base64)
                .map_err(|e| ApiError::bad_request(format!("{path}: not base64: {e}")))?,
        };
        size += bytes.len();
        if size > MAX_TEMPLATE_BYTES {
            return Err(too_large(format!(
                "the files of the template have more than {MAX_TEMPLATE_BYTES} bytes"
            )));
        }
        files.insert(path.clone(), typst::foundations::Bytes::new(bytes));
    }
    for required in ["main.typ", "data.json"] {
        if !files.contains_key(required) {
            return Err(ApiError::bad_request(format!(
                "the template needs a `{required}`"
            )));
        }
    }
    serde_json::from_slice::<serde::de::IgnoredAny>(&files["data.json"])
        .map_err(|e| ApiError::bad_request(format!("data.json isn't valid JSON: {e}")))?;
    Ok((files, size))
}

fn digest(files: &Files) -> String {
    let mut hash = Sha256::new();
    for (path, contents) in files {
        hash.update((path.len() as u64).to_be_bytes());
        hash.update(path);
        hash.update((contents.len() as u64).to_be_bytes());
        hash.update(contents);
    }
    hash.finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn parse(bytes: &[u8]) -> ApiResult<TemplateFiles> {
    serde_json::from_slice(bytes).map_err(|e| {
        ApiError::bad_request(format!(
            "expected {{\"files\": {{\"main.typ\": \"..\", \"data.json\": \"..\"}}}}: {e}"
        ))
    })
}

fn limit(ctx: &Ctx) -> ApiResult<Duration> {
    let seconds = ctx.var(RENDER_SECONDS).unwrap_or_else(|| "10".to_owned());
    match seconds.parse::<u64>() {
        Ok(n @ 1..=100) => Ok(Duration::from_secs(n)),
        _ => Err(Error::internal(format!(
            "{RENDER_SECONDS} must be a number of seconds from 1 to 100, not {seconds:?}"
        ))
        .into()),
    }
}

/// Renders an uploaded template, and waits for it no longer than the service allows.
pub(crate) async fn render(
    ctx: &Ctx,
    templates: &'static Templates,
    name: &str,
    files: Arc<Files>,
    json: Vec<u8>,
) -> ApiResult<Result<(Bytes, Vec<String>), RenderError>> {
    let limit = limit(ctx)?;
    let (template, now) = (name.to_owned(), ctx.now());
    let work = move || render_files(templates, &template, &files, json, now);
    match limit::within(limit, work).await {
        Ok(result) => Ok(result),
        Err(Ended::Late) => {
            rondine::warn!(
                ctx,
                "a render was given up and runs on",
                template = name,
                stuck = limit::stuck()
            );
            Ok(Err(RenderError::TooSlow {
                seconds: limit.as_secs(),
            }))
        }
        Err(Ended::Failed) => Err(Error::internal(format!("{name}: the render failed")).into()),
    }
}

/// The files of a version of a template, and its number. `None` if there is no such template.
pub(crate) async fn load(
    ctx: &Ctx,
    name: &str,
    version: Option<u32>,
) -> ApiResult<Option<(Arc<Files>, u32)>> {
    let Some(stored) = ctx.table::<Stored>().get(&key(name)).await? else {
        return Ok(None);
    };
    if stored.versions.is_empty() {
        return Ok(None);
    }
    let found = stored
        .find(version)
        .ok_or_else(|| no_version(name, version))?;
    Ok(Some((files(ctx, found).await?, found.version)))
}

fn no_version(name: &str, version: Option<u32>) -> ApiError {
    ApiError::not_found(format!(
        "the template {name:?} has no version {}",
        version.unwrap_or_default()
    ))
}

/// A version never changes, so what is in memory is never wrong.
static CACHE: Mutex<Vec<(String, Arc<Files>, usize)>> = Mutex::new(Vec::new());

async fn files(ctx: &Ctx, version: &StoredVersion) -> ApiResult<Arc<Files>> {
    if let Some(files) = cached(&version.digest) {
        return Ok(files);
    }
    let bundle = ctx.bucket::<Bundles>().get(&version.file).await?;
    let (files, size) = decode(&parse(&bundle.bytes)?)?;
    let files = Arc::new(files);
    remember(&version.digest, &files, size);
    Ok(files)
}

fn cached(digest: &str) -> Option<Arc<Files>> {
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let at = cache.iter().position(|(d, ..)| d == digest)?;
    // The one used last is at the end.
    let entry = cache.remove(at);
    let files = entry.1.clone();
    cache.push(entry);
    Some(files)
}

fn remember(digest: &str, files: &Arc<Files>, size: usize) {
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.retain(|(d, ..)| d != digest);
    cache.push((digest.to_owned(), files.clone(), size));
    while cache.len() > 1 && cache.iter().map(|(.., size)| size).sum::<usize>() > CACHE_BYTES {
        cache.remove(0);
    }
}

fn changed_meanwhile() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "the template changed at the same time, try again",
    )
}

fn is_conflict(e: &Error) -> bool {
    matches!(
        e.kind(),
        rondine::ErrorKind::Conflict | rondine::ErrorKind::PreconditionFailed
    )
}

pub(crate) async fn put(
    templates: &'static Templates,
    ctx: Ctx,
    req: RawRequest,
) -> ApiResult<RawResponse> {
    let name = name(req.param("name").unwrap_or_default(), "name")?;
    if templates.names().any(|n| n == name) {
        return Err(ApiError::conflict(format!(
            "the template {name:?} is built into the service"
        )));
    }
    let upload = parse(&req.body)?;
    let (files, size) = decode(&upload)?;
    let digest = digest(&files);
    let table = ctx.table::<Stored>();
    let earlier = table.get(&key(&name)).await?;
    if let Some(stored) = &earlier {
        if let Some(current) = stored.versions.last().filter(|v| v.digest == digest) {
            return Ok(RawResponse::json(StatusCode::OK, &stored.describe(current)));
        }
    }

    // The check: it must render with its own sample data, without warnings.
    let sample = files["data.json"].to_vec();
    let files = Arc::new(files);
    let problem = match render(&ctx, templates, &name, files.clone(), sample).await? {
        Ok((_, warnings)) if warnings.is_empty() => None,
        Ok((_, warnings)) => Some(warnings.join("\n")),
        Err(e) => Some(e.to_string()),
    };
    if let Some(problem) = problem {
        return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, problem));
    }

    let version = earlier.as_ref().map_or(0, |s| s.last) + 1;
    // The digest keeps two uploads apart that get the same number at the same time.
    let file = format!("{name}/{version:08}-{digest}.json");
    let bundle = serde_json::to_vec(&upload).map_err(|e| Error::internal(e.to_string()))?;
    let bundles = ctx.bucket::<Bundles>();
    bundles
        .put(&file, bundle)
        .content_type("application/json")
        .await?;
    let added = StoredVersion {
        version,
        digest: digest.clone(),
        size: size as u64,
        created_at: ctx.now(),
        file: file.clone(),
    };
    let mut dropped = Vec::new();
    let written = match earlier {
        Some(mut stored) => {
            stored.last = version;
            stored.versions.push(added);
            while stored.versions.len() > MAX_VERSIONS {
                dropped.push(stored.versions.remove(0).file);
            }
            table.replace(&stored).await.map(|_| stored.into_inner())
        }
        None => {
            let stored = Stored {
                kind: KIND.to_owned(),
                name: name.clone(),
                last: version,
                versions: vec![added],
            };
            table.insert(&stored).await.map(|_| stored)
        }
    };
    let stored = match written {
        Ok(stored) => stored,
        Err(e) if is_conflict(&e) => {
            bundles.delete(&file).await?;
            return Err(changed_meanwhile());
        }
        Err(e) => return Err(e.into()),
    };
    for file in dropped {
        bundles.delete(&file).await?;
    }
    remember(&digest, &files, size);
    let current = stored.versions.last().expect("just added");
    Ok(RawResponse::json(
        StatusCode::CREATED,
        &stored.describe(current),
    ))
}

#[derive(Deserialize)]
pub(crate) struct VersionParam {
    pub version: Option<u32>,
}

pub(crate) fn query<T: serde::de::DeserializeOwned>(req: &RawRequest) -> ApiResult<T> {
    serde_urlencoded::from_str(req.query.as_deref().unwrap_or_default())
        .map_err(|e| ApiError::bad_request(e.to_string()))
}

pub(crate) async fn get(ctx: Ctx, req: RawRequest) -> ApiResult<RawResponse> {
    let name = name(req.param("name").unwrap_or_default(), "name")?;
    let asked: VersionParam = query(&req)?;
    let none = || ApiError::not_found(format!("there is no template {name:?}"));
    let stored = ctx
        .table::<Stored>()
        .get(&key(&name))
        .await?
        .ok_or_else(none)?;
    if stored.versions.is_empty() {
        return Err(none());
    }
    let version = stored
        .find(asked.version)
        .ok_or_else(|| no_version(&name, asked.version))?;
    let bundle = ctx.bucket::<Bundles>().get(&version.file).await?;
    let answer = WithFiles {
        template: stored.describe(version),
        files: parse(&bundle.bytes)?,
    };
    Ok(RawResponse::json(StatusCode::OK, &answer))
}

pub(crate) async fn list(ctx: Ctx, req: RawRequest) -> ApiResult<RawResponse> {
    #[derive(Deserialize)]
    struct Params {
        prefix: Option<String>,
        cursor: Option<String>,
    }
    let params: Params = query(&req)?;
    let mut all = ctx
        .table::<Stored>()
        .query(Stored::partition(&KIND.to_owned()))
        .limit(PAGE)
        .cursor(params.cursor);
    if let Some(prefix) = params.prefix.filter(|p| !p.is_empty()) {
        all = all.sort_key(SortKey::begins_with(&name(&prefix, "prefix")?));
    }
    let page = all.await?;
    let items: Vec<TemplateSummary> = page
        .items
        .iter()
        // Deleted ones have no versions.
        .filter_map(|stored| {
            let current = stored.versions.last()?;
            Some(TemplateSummary {
                name: stored.name.clone(),
                version: current.version,
                size: current.size,
                created_at: current.created_at,
            })
        })
        .collect();
    let page = Page {
        items,
        cursor: page.cursor,
    };
    Ok(RawResponse::json(StatusCode::OK, &page))
}

pub(crate) async fn delete(ctx: Ctx, req: RawRequest) -> ApiResult<RawResponse> {
    let name = name(req.param("name").unwrap_or_default(), "name")?;
    let table = ctx.table::<Stored>();
    if let Some(mut stored) = table.get(&key(&name)).await? {
        // The record first: a `PUT` at the same moment then keeps its files. If this stops
        // halfway, files stay in the bucket that nothing points to.
        let files: Vec<String> = stored.versions.drain(..).map(|v| v.file).collect();
        match table.replace(&stored).await {
            Ok(_) => {}
            Err(e) if is_conflict(&e) => return Err(changed_meanwhile()),
            Err(e) => return Err(e.into()),
        }
        for file in files {
            ctx.bucket::<Bundles>().delete(&file).await?;
        }
    }
    Ok(RawResponse::new(StatusCode::NO_CONTENT))
}
