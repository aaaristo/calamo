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
mod service;
mod templates;
mod world;

pub use calamo_macros::templates;
pub use error::RenderError;
pub use service::{service, Document, Link, KEEP_DAYS, MAX_DIRECT_BYTES};
pub use templates::{Limits, Templates};

use bytes::Bytes;
use rondine::Timestamp;
use serde::Serialize;
use typst::diag::{SourceDiagnostic, Warned};
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;
use world::RenderWorld;

/// Renders `<template>/main.typ` to a PDF. `data` takes the place of `<template>/data.json`, and
/// `now` is the date the document sees.
///
/// The same input always gives the same bytes.
pub fn render(
    templates: &Templates,
    template: &str,
    data: &impl Serialize,
    now: Timestamp,
) -> Result<Bytes, RenderError> {
    let json = serde_json::to_vec(data).map_err(|e| RenderError::Data(e.to_string()))?;
    render_json(templates, template, json, now).map(|(pdf, _)| pdf)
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
        let Some(sample) = templates.file(&format!("{name}/data.json")) else {
            problems.push(format!("{name}: there is no data.json with sample data"));
            continue;
        };
        match render_json(templates, name, sample.to_vec(), Timestamp::UNIX_EPOCH) {
            Ok((_, warnings)) => problems.extend(warnings),
            Err(e) => problems.push(e.to_string()),
        }
    }
    problems
}

/// Returns the PDF and Typst's warnings.
fn render_json(
    templates: &Templates,
    template: &str,
    json: Vec<u8>,
    now: Timestamp,
) -> Result<(Bytes, Vec<String>), RenderError> {
    let limits = templates.limits();
    if json.len() > limits.data_bytes {
        return Err(RenderError::TooMuchData {
            bytes: json.len(),
            limit: limits.data_bytes,
        });
    }
    let world = RenderWorld::new(templates, template, json, now)?;
    let result = compile(&world).and_then(|(document, warnings)| {
        let pages = document.pages().len();
        if pages > limits.pages {
            return Err(RenderError::TooManyPages {
                pages,
                limit: limits.pages,
            });
        }
        let options = PdfOptions {
            timestamp: world.pdf_timestamp(),
            ..PdfOptions::default()
        };
        let pdf = typst_pdf::pdf(&document, &options)
            .map_err(|e| RenderError::from_diagnostics(&world, &e))?;
        Ok((
            pdf.into(),
            warnings
                .iter()
                .map(|w| error::describe(&world, w))
                .collect(),
        ))
    });
    // Typst keeps results of earlier work and never drops them by itself. Keeping none is as fast,
    // since the data differs each time, and long documents need much less memory (DESIGN.md, 4).
    typst::comemo::evict(0);
    result
}

fn compile(world: &RenderWorld) -> Result<(PagedDocument, Vec<SourceDiagnostic>), RenderError> {
    let Warned { output, warnings } = typst::compile::<PagedDocument>(world);
    let document = output.map_err(|e| RenderError::from_diagnostics(world, &e))?;
    glyphs::check(world, &document)?;
    Ok((document, warnings.to_vec()))
}

#[cfg(test)]
mod pictures;
