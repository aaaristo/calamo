use calamo::{templates, Templates};
use rondine::prelude::*;

static TEMPLATES: Templates = templates!("../../../templates");

pub fn app() -> App {
    calamo::service("pdf", &TEMPLATES)
}
