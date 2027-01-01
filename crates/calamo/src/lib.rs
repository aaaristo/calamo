//! Calamo: PDF documents from Typst templates and JSON, on any cloud, built on Rondine.
//!
//! ```no_run
//! # use rondine::Timestamp;
//! # let (invoice, now) = ((), Timestamp::UNIX_EPOCH);
//! use calamo::{render, templates, Templates};
//!
//! static TEMPLATES: Templates = templates!("../../templates");
//!
//! let pdf = render(&TEMPLATES, "invoice", &invoice, now)?; // in a handler: ctx.now()
//! # Ok::<(), calamo::RenderError>(())
//! ```
//!
//! See `DESIGN.md` at the root of the repository.

mod error;
mod fonts;
mod glyphs;
mod limit;
mod service;
mod templates;
mod uploads;
mod world;

pub use calamo_macros::templates;
pub use error::RenderError;
pub use fonts::{FontFiles, RemoteFont};
pub use service::{app, service, Document, Link, KEEP_DAYS, MAX_DIRECT_BYTES};
pub use templates::{Limits, Templates};
pub use uploads::{
    Template, TemplateFile, TemplateFiles, TemplateSummary, TemplateVersion, MAX_TEMPLATE_BYTES,
    MAX_TEMPLATE_FILES, MAX_VERSIONS, RENDER_SECONDS,
};

use bytes::Bytes;
use fonts::Loaded;
use rondine::{Ctx, Timestamp};
use serde::Serialize;
use std::collections::BTreeSet;
use typst::diag::{SourceDiagnostic, Warned};
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;
use world::RenderWorld;

/// Renders `<template>/main.typ` to a PDF. `data` takes the place of `<template>/data.json`, and
/// `now` is the date the document sees.
///
/// The same input always gives the same bytes. Fonts of `fonts/index.json` need [`render_with`].
pub fn render(
    templates: &Templates,
    template: &str,
    data: &impl Serialize,
    now: Timestamp,
) -> Result<Bytes, RenderError> {
    render_json(templates, template, to_json(data)?, now).map(|(pdf, _)| pdf)
}

/// Like [`render`], and loads the fonts of `fonts/index.json` that the document needs. Each one is
/// downloaded once and then kept in the bucket [`FontFiles`], which the app must register.
pub async fn render_with(
    ctx: &Ctx,
    templates: &Templates,
    template: &str,
    data: &impl Serialize,
) -> Result<Bytes, RenderError> {
    let json = to_json(data)?;
    render_json_with(ctx, templates, template, json, ctx.now())
        .await
        .map(|(pdf, _)| pdf)
}

/// Renders every template with its own `data.json`, and returns what's wrong with them. Warnings
/// count too, such as a font that doesn't exist. Meant for a test:
///
/// ```no_run
/// # use calamo::{templates, Templates};
/// # static TEMPLATES: Templates = templates!("../../templates");
/// assert_eq!(calamo::check(&TEMPLATES), Vec::<String>::new());
/// ```
pub fn check(templates: &Templates) -> Vec<String> {
    let mut problems = Vec::new();
    for name in templates.names() {
        match sample(templates, name) {
            Ok(json) => report(
                render_json(templates, name, json, Timestamp::UNIX_EPOCH),
                &mut problems,
            ),
            Err(problem) => problems.push(problem),
        }
    }
    problems
}

/// Like [`check`], for templates that use fonts of `fonts/index.json`. In a test, take the `ctx` of a
/// `LocalRuntime`; it downloads the fonts.
pub async fn check_with(ctx: &Ctx, templates: &Templates) -> Vec<String> {
    let mut problems = Vec::new();
    for name in templates.names() {
        match sample(templates, name) {
            Ok(json) => report(
                render_json_with(ctx, templates, name, json, Timestamp::UNIX_EPOCH).await,
                &mut problems,
            ),
            Err(problem) => problems.push(problem),
        }
    }
    problems
}

fn sample(templates: &Templates, name: &str) -> Result<Vec<u8>, String> {
    let sample = templates.file(&format!("{name}/data.json"));
    sample
        .map(<[u8]>::to_vec)
        .ok_or_else(|| format!("{name}: there is no data.json with sample data"))
}

fn report(result: Result<Rendered, RenderError>, problems: &mut Vec<String>) {
    match result {
        Ok((_, warnings)) => problems.extend(warnings),
        Err(e) => problems.push(e.to_string()),
    }
}

fn to_json(data: &impl Serialize) -> Result<Vec<u8>, RenderError> {
    serde_json::to_vec(data).map_err(|e| RenderError::Data(e.to_string()))
}

/// The PDF and Typst's warnings.
type Rendered = (Bytes, Vec<String>);

/// The result of one attempt, and the remote fonts it asked for.
type Attempt = (Result<Rendered, RenderError>, BTreeSet<usize>);

fn render_json(
    templates: &Templates,
    template: &str,
    json: Vec<u8>,
    now: Timestamp,
) -> Result<Rendered, RenderError> {
    let json = check_size(templates, json)?;
    let (result, asked) = attempt(templates, template, json, now, &Loaded::new())?;
    if !asked.is_empty() {
        let names = templates.fonts()?.names(&asked);
        return Err(RenderError::Font(format!(
            "{template}: the font {names} isn't built in, use `render_with` or `check_with`"
        )));
    }
    result
}

async fn render_json_with(
    ctx: &Ctx,
    templates: &Templates,
    template: &str,
    json: Vec<u8>,
    now: Timestamp,
) -> Result<Rendered, RenderError> {
    /// A font can lead to the next one, but not forever.
    const ATTEMPTS: usize = 8;
    let json = check_size(templates, json)?;
    let fonts = templates.fonts()?;
    let limit = templates.limits().font_bytes;
    let mut loaded = fonts.cached();
    for _ in 0..ATTEMPTS {
        let (result, asked) = attempt(templates, template, json.clone(), now, &loaded)?;
        if asked.iter().all(|file| loaded.contains_key(file)) {
            fonts.used(&asked, limit);
            return result;
        }
        // Without all fonts, even an error may be wrong.
        drop(result);
        fonts.load(ctx, &asked, &mut loaded, limit).await?;
    }
    Err(RenderError::Font(format!(
        "{template}: the document keeps asking for more fonts"
    )))
}

fn check_size(
    templates: &Templates,
    json: Vec<u8>,
) -> Result<typst::foundations::Bytes, RenderError> {
    let limit = templates.limits().data_bytes;
    if json.len() > limit {
        return Err(RenderError::TooMuchData {
            bytes: json.len(),
            limit,
        });
    }
    Ok(typst::foundations::Bytes::new(json))
}

fn attempt(
    templates: &Templates,
    template: &str,
    json: typst::foundations::Bytes,
    now: Timestamp,
    loaded: &Loaded,
) -> Result<Attempt, RenderError> {
    let world = RenderWorld::new(templates, template, json, now, loaded)?;
    Ok(run(templates, &world))
}

/// Renders an uploaded template, which sees only `files`. The fonts and limits are those of `templates`.
pub(crate) fn render_files(
    templates: &Templates,
    name: &str,
    files: &world::Files,
    json: Vec<u8>,
    now: Timestamp,
) -> Result<Rendered, RenderError> {
    let json = check_size(templates, json)?;
    let loaded = Loaded::new();
    let world = RenderWorld::uploaded(templates, name, files, json, now, &loaded)?;
    let (result, asked) = run(templates, &world);
    if !asked.is_empty() {
        let names = templates.fonts()?.names(&asked);
        return Err(RenderError::Font(format!(
            "{name}: the font {names} isn't built in, and uploaded templates can't load fonts"
        )));
    }
    result
}

fn run(templates: &Templates, world: &RenderWorld) -> Attempt {
    let limit = templates.limits().pages;
    let result = compile(world).and_then(|(document, warnings)| {
        let pages = document.pages().len();
        if pages > limit {
            return Err(RenderError::TooManyPages { pages, limit });
        }
        let options = PdfOptions {
            timestamp: world.pdf_timestamp(),
            ..PdfOptions::default()
        };
        let pdf = typst_pdf::pdf(&document, &options)
            .map_err(|e| RenderError::from_diagnostics(world, &e))?;
        Ok((
            pdf.into(),
            warnings.iter().map(|w| error::describe(world, w)).collect(),
        ))
    });
    // Typst keeps results of earlier work and never drops them by itself. Keeping none is as fast,
    // since the data differs each time, and long documents need much less memory (DESIGN.md, 4).
    typst::comemo::evict(0);
    (result, world.asked())
}

fn compile(world: &RenderWorld) -> Result<(PagedDocument, Vec<SourceDiagnostic>), RenderError> {
    let Warned { output, warnings } = typst::compile::<PagedDocument>(world);
    let document = output.map_err(|e| RenderError::from_diagnostics(world, &e))?;
    glyphs::check(world, &document)?;
    Ok((document, warnings.to_vec()))
}

#[cfg(test)]
mod pictures;
