//! Compares pages with saved pictures, to notice changes after an update of Typst.
//!
//! After an intended change, look at the new pictures and save them with
//! `UPDATE_PICTURES=1 cargo test -p calamo pictures`.

use crate::fonts::Loaded;
use crate::world::RenderWorld;
use crate::{compile, Templates};
use rondine::Timestamp;
use std::path::Path;

static TEMPLATES: Templates = Templates::new(&[
    (
        "invoice/main.typ",
        include_bytes!("../../../templates/invoice/main.typ"),
    ),
    (
        "invoice/logo.svg",
        include_bytes!("../../../templates/invoice/logo.svg"),
    ),
]);

/// How much a colour value may differ. Processors round a little differently.
const TOLERANCE: u8 = 8;

#[test]
fn invoice() {
    compare(
        "invoice",
        include_bytes!("../../../templates/invoice/data.json"),
    );
}

fn compare(template: &str, json: &[u8]) {
    let loaded = Loaded::new();
    let world = RenderWorld::new(
        &TEMPLATES,
        template,
        typst::foundations::Bytes::new(json.to_vec()),
        Timestamp::from_millis(1_798_416_000_000),
        &loaded,
    )
    .unwrap();
    let (document, _) = compile(&world).unwrap();
    for (i, page) in document.pages().iter().enumerate() {
        let picture = typst_render::render(
            page,
            &typst_render::RenderOptions {
                pixel_per_pt: 1.5.into(),
                ..Default::default()
            },
        );
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/pictures/{template}-{}.png", i + 1));
        if std::env::var_os("UPDATE_PICTURES").is_some() {
            picture.save_png(&path).unwrap();
            continue;
        }
        let saved = tiny_skia::Pixmap::load_png(&path)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            (picture.width(), picture.height()),
            (saved.width(), saved.height()),
            "size of {template}, page {}",
            i + 1
        );
        let different = picture
            .data()
            .iter()
            .zip(saved.data())
            .filter(|(a, b)| a.abs_diff(**b) > TOLERANCE)
            .count();
        if different > 0 {
            let new = std::env::temp_dir().join(format!("calamo-{template}-{}.png", i + 1));
            picture.save_png(&new).unwrap();
            panic!(
                "{template}, page {} changed in {different} values: compare {} with {}",
                i + 1,
                new.display(),
                path.display()
            );
        }
    }
}
