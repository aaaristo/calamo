//! Finds characters that no font has. Typst draws an empty box for them, which nobody would notice
//! until a customer gets an invoice without their name.

use crate::world::RenderWorld;
use crate::RenderError;
use typst::diag::SourceDiagnostic;
use typst::layout::{Frame, FrameItem};
use typst_layout::PagedDocument;

/// Enough to understand the problem.
const MAX_REPORTED: usize = 5;

pub(crate) fn check(world: &RenderWorld, document: &PagedDocument) -> Result<(), RenderError> {
    let mut missing = Vec::new();
    for page in document.pages() {
        find(&page.frame, &mut missing);
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(RenderError::from_diagnostics(world, &missing))
}

fn find(frame: &Frame, missing: &mut Vec<SourceDiagnostic>) {
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(group) => find(&group.frame, missing),
            FrameItem::Text(text) => {
                // Glyph 0 is what every font shows for a character it doesn't have.
                for glyph in text.glyphs.iter().filter(|g| g.id == 0) {
                    let character = text.text.get(glyph.range()).unwrap_or_default();
                    let error = SourceDiagnostic::error(
                        glyph.span.0,
                        format!("no font has the character {character:?}"),
                    );
                    if missing.len() < MAX_REPORTED && !missing.contains(&error) {
                        missing.push(error);
                    }
                }
            }
            _ => {}
        }
    }
}
