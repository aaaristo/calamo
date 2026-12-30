//! Fonts of `fonts/index.json`, with a fake download.

use calamo::{
    check, check_with, render, render_with, FontFiles, Limits, RemoteFont, RenderError, Templates,
};
use rondine::prelude::*;
use rondine_local::LocalRuntime;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const URL: &str = "https://fonts.example.com/mono-1.0.ttf";
/// Libertinus Serif doesn't have it, DejaVu Sans Mono does.
const TEXT: &str = "hello ▓";

fn mono() -> &'static [u8] {
    let is_mono = |f: &&[u8]| {
        typst::text::Font::iter(typst::foundations::Bytes::new(f.to_vec())).any(|f| {
            f.info().family == "DejaVu Sans Mono" && f.info().variant == Default::default()
        })
    };
    typst_assets::fonts().find(is_mono).unwrap()
}

/// New ones each time, because they remember the fonts they loaded.
fn templates() -> Templates {
    let index = serde_json::to_vec(&[RemoteFont::new(URL, mono().to_vec()).unwrap()]).unwrap();
    let main: &[u8] = b"#json(\"data.json\")";
    let named: &[u8] = b"#set text(font: \"DejaVu Sans Mono\")\nhello";
    Templates::new(Box::leak(Box::new([
        ("text/main.typ", main),
        ("text/data.json", b"\"hello\"" as &[u8]),
        ("named/main.typ", named),
        ("named/data.json", b"{}"),
        ("fonts/index.json", index.leak()),
    ])))
}

/// An app whose downloads give `file`, and how many there were.
fn app(file: &'static [u8]) -> (LocalRuntime, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let runtime = LocalRuntime::builder(App::new("test").bucket::<FontFiles>())
        .in_memory()
        .manual_clock(Timestamp::UNIX_EPOCH)
        .fetch_handler(move |req| {
            assert_eq!(req.url, URL);
            seen.fetch_add(1, Ordering::SeqCst);
            async move {
                Ok(FetchResponse {
                    status: StatusCode::OK,
                    headers: HeaderMap::new(),
                    body: Bytes::from_static(file),
                })
            }
        })
        .build()
        .unwrap();
    (runtime, count)
}

#[tokio::test]
async fn a_font_is_downloaded_once_and_only_if_needed() {
    let (app, downloads) = app(mono());
    let count = || downloads.load(Ordering::SeqCst);
    let first = templates();
    render_with(app.ctx(), &first, "text", &"hello")
        .await
        .unwrap();
    assert_eq!(count(), 0, "not needed");

    let cold = render_with(app.ctx(), &first, "text", &TEXT).await.unwrap();
    assert_eq!(count(), 1);
    let warm = render_with(app.ctx(), &first, "text", &TEXT).await.unwrap();
    assert_eq!(cold, warm, "a loaded font changes nothing");
    // another instance of the same app: from the bucket
    let other = render_with(app.ctx(), &templates(), "text", &TEXT)
        .await
        .unwrap();
    assert_eq!(cold, other);
    assert_eq!(downloads.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn without_a_ctx_the_error_says_what_to_do() {
    let templates = templates();
    let now = Timestamp::UNIX_EPOCH;
    render(&templates, "text", &"hello", now).unwrap();
    let Err(RenderError::Font(message)) = render(&templates, "text", &TEXT, now) else {
        panic!()
    };
    assert_eq!(
        message,
        "text: the font DejaVu Sans Mono isn't built in, use `render_with` or `check_with`"
    );
    assert_eq!(check(&templates).len(), 1);
    let (app, _) = app(mono());
    assert_eq!(
        check_with(app.ctx(), &templates).await,
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn a_changed_file_is_refused() {
    let (app, downloads) = app(b"something else");
    let templates = templates();
    for i in 1..=2 {
        let e = render_with(app.ctx(), &templates, "text", &TEXT)
            .await
            .unwrap_err();
        assert_eq!(
            e,
            RenderError::Font("the font DejaVu Sans Mono can't be loaded".into())
        );
        assert_eq!(downloads.load(Ordering::SeqCst), i, "not kept");
    }
}

#[tokio::test]
async fn fonts_have_a_limit() {
    let (app, downloads) = app(mono());
    let small = templates().with_limits(Limits {
        font_bytes: 100_000,
        ..Limits::DEFAULT
    });
    let e = render_with(app.ctx(), &small, "named", &())
        .await
        .unwrap_err();
    assert_eq!(
        e,
        RenderError::TooManyFonts {
            bytes: mono().len(),
            limit: 100_000
        }
    );
    assert_eq!(downloads.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn fonts_used_least_recently_leave_the_memory() {
    // two different files with the same characters, and room for one
    let bold = typst_assets::fonts()
        .find(|f| {
            typst::text::Font::iter(typst::foundations::Bytes::new(f.to_vec())).any(|f| {
                f.info().family == "DejaVu Sans Mono"
                    && f.info().variant.weight.to_number() == 700
                    && f.info().variant.style == Default::default()
            })
        })
        .unwrap();
    let fonts = [
        RemoteFont::new("https://x.example/regular", mono().to_vec()).unwrap(),
        RemoteFont::new("https://x.example/bold", bold.to_vec()).unwrap(),
    ];
    let index = serde_json::to_vec(&fonts).unwrap();
    let templates = Templates::new(Box::leak(Box::new([
        (
            "regular/main.typ",
            b"#set text(font: \"DejaVu Sans Mono\")\nhello" as &[u8],
        ),
        (
            "bold/main.typ",
            b"#set text(font: \"DejaVu Sans Mono\", weight: 700)\nhello",
        ),
        (
            "both/main.typ",
            b"#set text(font: \"DejaVu Sans Mono\")\nhello *hello*",
        ),
        ("fonts/index.json", index.leak()),
    ])))
    .with_limits(Limits {
        font_bytes: 400_000,
        ..Limits::DEFAULT
    });
    let downloads = Arc::new(AtomicUsize::new(0));
    let seen = downloads.clone();
    let app = LocalRuntime::builder(App::new("test").bucket::<FontFiles>())
        .in_memory()
        .manual_clock(Timestamp::UNIX_EPOCH)
        .fetch_handler(move |req| {
            seen.fetch_add(1, Ordering::SeqCst);
            let file = if req.url.ends_with("bold") {
                bold
            } else {
                mono()
            };
            async move {
                Ok(FetchResponse {
                    status: StatusCode::OK,
                    headers: HeaderMap::new(),
                    body: Bytes::from_static(file),
                })
            }
        })
        .build()
        .unwrap();
    // With an empty bucket, every font that isn't in memory is downloaded.
    for (name, count) in [
        ("regular", 1),
        ("regular", 1),
        ("bold", 2),
        ("bold", 2),
        ("regular", 3),
    ] {
        render_with(app.ctx(), &templates, name, &()).await.unwrap();
        assert_eq!(downloads.load(Ordering::SeqCst), count, "{name}");
        for font in &fonts {
            app.ctx()
                .bucket::<FontFiles>()
                .delete(font.sha256.as_str())
                .await
                .unwrap();
        }
    }
    let e = render_with(app.ctx(), &templates, "both", &())
        .await
        .unwrap_err();
    assert!(matches!(e, RenderError::TooManyFonts { .. }));
}

#[tokio::test]
async fn requests_at_the_same_time_share_fonts() {
    let (app, _) = app(mono());
    let templates = templates();
    let render = || render_with(app.ctx(), &templates, "text", &TEXT);
    let (a, b, c) = tokio::join!(render(), render(), render());
    let a = a.unwrap();
    assert_eq!(a, b.unwrap());
    assert_eq!(a, c.unwrap());
}
