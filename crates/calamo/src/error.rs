use crate::world::RenderWorld;
use std::fmt;
use typst::diag::SourceDiagnostic;
use typst::{World, WorldExt};

/// Why a document couldn't be rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RenderError {
    /// There is no template with this name.
    UnknownTemplate(String),
    /// The data can't be written as JSON.
    Data(String),
    /// The data is larger than [`Limits::data_bytes`](crate::Limits).
    TooMuchData { bytes: usize, limit: usize },
    /// The document is longer than [`Limits::pages`](crate::Limits).
    TooManyPages { pages: usize, limit: usize },
    /// The document needs more fonts at once than [`Limits::font_bytes`](crate::Limits).
    TooManyFonts { bytes: usize, limit: usize },
    /// A font can't be loaded.
    Font(String),
    /// The render took longer than the service allows.
    TooSlow { seconds: u64 },
    /// A mistake in the template, or data that doesn't fit it: `invoice/main.typ:4: message`,
    /// one line per mistake.
    Template(String),
}

impl RenderError {
    pub(crate) fn from_diagnostics(world: &RenderWorld, diagnostics: &[SourceDiagnostic]) -> Self {
        let lines: Vec<String> = diagnostics.iter().map(|d| describe(world, d)).collect();
        RenderError::Template(lines.join("\n"))
    }
}

pub(crate) fn describe(world: &RenderWorld, d: &SourceDiagnostic) -> String {
    let Some(id) = d.span.id() else {
        return d.message.to_string();
    };
    let path = format!("{}{}", world.prefix(), id.get().vpath().get_without_slash());
    let line = world
        .range(d.span)
        .and_then(|range| world.source(id).ok()?.lines().byte_to_line(range.start));
    match line {
        Some(line) => format!("{path}:{}: {}", line + 1, d.message),
        None => format!("{path}: {}", d.message),
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenderError::UnknownTemplate(name) => write!(f, "there is no template {name:?}"),
            RenderError::Data(message) => write!(f, "the data can't be written as JSON: {message}"),
            RenderError::TooMuchData { bytes, limit } => {
                write!(f, "the data has {bytes} bytes, and the limit is {limit}")
            }
            RenderError::TooManyPages { pages, limit } => write!(
                f,
                "the document has {pages} pages, and the limit is {limit}"
            ),
            RenderError::TooManyFonts { bytes, limit } => write!(
                f,
                "the document needs fonts of {bytes} bytes, and the limit is {limit}"
            ),
            RenderError::TooSlow { seconds } => {
                write!(f, "the render took longer than {seconds} s")
            }
            RenderError::Font(message) => f.write_str(message),
            RenderError::Template(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for RenderError {}
