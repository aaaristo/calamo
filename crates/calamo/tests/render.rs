use calamo::{check, render, templates, Limits, RenderError, Templates};
use rondine::Timestamp;
use serde_json::{json, Value};

static SAMPLES: Templates = templates!("../../templates");

static TEMPLATES: Templates = Templates::new(&[
    (
        "invoice/main.typ",
        include_bytes!("../../../templates/invoice/main.typ"),
    ),
    (
        "invoice/logo.svg",
        include_bytes!("../../../templates/invoice/logo.svg"),
    ),
    (
        "today/main.typ",
        b"#assert.eq(datetime.today().display(), json(\"data.json\"))",
    ),
    // Fails with the data as the message, which shows what the template received.
    ("echo/main.typ", b"\n#panic(json(\"data.json\"))"),
    (
        "import/main.typ",
        b"#import \"../shared/lib.typ\": x\n#assert.eq(x, 1)",
    ),
    ("shared/lib.typ", b"#let x = 1"),
    ("text/main.typ", b"#json(\"data.json\")"),
    (
        "pages/main.typ",
        b"#for _ in range(json(\"data.json\")) { pagebreak() }",
    ),
    (
        "package/main.typ",
        b"#import \"@preview/one:1.0.0\": x\n#assert.eq(x, 1)",
    ),
    ("no-package/main.typ", b"#import \"@preview/two:1.0.0\": x"),
    (
        "packages/preview/one/1.0.0/typst.toml",
        b"[package]\nname = \"one\"\nversion = \"1.0.0\"\nentrypoint = \"lib.typ\"",
    ),
    ("packages/preview/one/1.0.0/lib.typ", b"#let x = 1"),
])
.with_limits(Limits {
    data_bytes: 2000,
    pages: 3,
    ..Limits::DEFAULT
});

const NOW: Timestamp = Timestamp::from_millis(1_798_416_000_000); // 2026-12-28T00:00:00Z

fn sample() -> Value {
    serde_json::from_slice(include_bytes!("../../../templates/invoice/data.json")).unwrap()
}

fn template_error(name: &str, data: Value) -> String {
    match render(&TEMPLATES, name, &data, NOW) {
        Err(RenderError::Template(message)) => message,
        other => panic!(
            "expected a template error, got {:?}",
            other.map(|pdf| pdf.len())
        ),
    }
}

#[test]
fn same_input_same_pdf() {
    let first = render(&TEMPLATES, "invoice", &sample(), NOW).unwrap();
    assert!(first.starts_with(b"%PDF-"));
    let mut other = sample();
    other["number"] = json!("other");
    assert_ne!(first, render(&TEMPLATES, "invoice", &other, NOW).unwrap());
    assert_eq!(
        first,
        render(&TEMPLATES, "invoice", &sample(), NOW).unwrap()
    );
}

#[test]
fn data_of_one_request_never_reaches_another() {
    for i in 0..20 {
        let message = template_error("echo", json!(format!("request-{i}")));
        assert!(message.ends_with(&format!(" request-{i}")), "{message}");
    }
}

#[test]
fn date_comes_from_the_caller() {
    render(&TEMPLATES, "today", &"2026-12-28", NOW).unwrap();
    render(&TEMPLATES, "today", &"1970-01-01", Timestamp::UNIX_EPOCH).unwrap();
}

#[test]
fn templates_can_share_files() {
    render(&TEMPLATES, "import", &(), NOW).unwrap();
}

#[test]
fn errors_name_the_file_and_line() {
    let mut data = sample();
    data.as_object_mut().unwrap().remove("customer");
    let line = include_str!("../../../templates/invoice/main.typ")
        .lines()
        .position(|l| l.contains("data.customer"))
        .unwrap()
        + 1;
    assert_eq!(
        template_error("invoice", data),
        format!("invoice/main.typ:{line}: dictionary does not contain key \"customer\"")
    );
}

#[test]
fn unknown_template() {
    assert_eq!(
        render(&TEMPLATES, "nope", &(), NOW),
        Err(RenderError::UnknownTemplate("nope".into()))
    );
}

#[test]
fn samples_have_no_problems() {
    assert_eq!(SAMPLES.names().collect::<Vec<_>>(), ["invoice"]);
    assert_eq!(check(&SAMPLES), Vec::<String>::new());
}

#[test]
fn check_finds_problems() {
    static BROKEN: Templates = Templates::new(&[
        ("a/main.typ", b"hello"),
        ("b/main.typ", b"#set text(font: \"Nope\")\nhello"),
        ("b/data.json", b"{}"),
        ("c/main.typ", b"#json(\"data.json\").name"),
        ("c/data.json", b"{}"),
    ]);
    assert_eq!(
        check(&BROKEN),
        [
            "a: there is no data.json with sample data",
            "b/main.typ:1: unknown font family: nope",
            "c/main.typ:1: dictionary does not contain key \"name\"",
        ]
    );
}

#[test]
fn characters_without_a_font_are_errors() {
    render(&TEMPLATES, "text", &"Łódź, Αθήνα, Київ, 10 €", NOW).unwrap();
    assert_eq!(template_error("text", json!("Ms 山 田")), "text/main.typ:1: no font has the character \"山\"\ntext/main.typ:1: no font has the character \"田\"");
}

#[test]
fn fonts_of_the_templates_folder() {
    let mono = typst_assets::fonts()
        .find(|f| {
            typst::text::Font::iter(typst::foundations::Bytes::new(*f))
                .any(|f| f.info().family == "DejaVu Sans Mono")
        })
        .unwrap();
    let main: &[u8] = b"#set text(font: \"DejaVu Sans Mono\")\nhello";
    let files = Box::leak(Box::new([
        ("mono/main.typ", main),
        ("mono/data.json", b"{}" as &[u8]),
        ("fonts/Mono.TTF", mono),
    ]));
    assert_eq!(check(&Templates::new(files)), Vec::<String>::new());
}

#[test]
fn limits() {
    assert_eq!(
        render(&TEMPLATES, "text", &"x".repeat(1999), NOW),
        Err(RenderError::TooMuchData {
            bytes: 2001,
            limit: 2000
        })
    );
    render(&TEMPLATES, "pages", &2, NOW).unwrap();
    assert_eq!(
        render(&TEMPLATES, "pages", &3, NOW),
        Err(RenderError::TooManyPages { pages: 4, limit: 3 })
    );
}

#[test]
fn packages_come_from_the_templates_folder() {
    render(&TEMPLATES, "package", &(), NOW).unwrap();
    let message = template_error("no-package", json!(null));
    assert!(
        message.starts_with("no-package/main.typ:1: package not found"),
        "{message}"
    );
}
