//! A PDF service: copy this crate, put your templates in a folder and deploy it as a private app.

use calamo::{templates, Templates};
use rondine::prelude::*;

pub static TEMPLATES: Templates = templates!("../../templates");

pub fn app() -> App {
    calamo::service("pdf", &TEMPLATES)
}
