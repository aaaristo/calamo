# Calamo

Turns a template and some JSON into a PDF, in your own AWS, Azure, Google Cloud or Cloudflare account,
or on your laptop. No browser and no server to run. Built on
[Rondine](https://github.com/aaaristo/rondine) and [Typst](https://github.com/typst/typst). *Calamo* is
Italian for the hollow shaft of a feather, once cut to make a pen.

**Status: early.** The library and the service work, and the service was tested on all four clouds. Start with
[`DESIGN.md`](https://github.com/aaaristo/calamo/blob/main/DESIGN.md).

There are two ways to use it.

## As a library, with templates built into your app

Inside a [Rondine](https://github.com/aaaristo/rondine) app, after `cargo add calamo`. The templates are a
folder in your repository and change with a deployment:

```rust
static TEMPLATES: Templates = templates!("templates");

let pdf = calamo::render(&TEMPLATES, "invoice", &invoice, ctx.now())?;
```

`calamo::service("pdf", &TEMPLATES)` makes a private app of the same templates, which other apps call;
see [`examples/pdf`](https://github.com/aaaristo/calamo/blob/main/examples/pdf/src/lib.rs).

## As a service, with templates that change while it runs

`calamo::app()` is a ready app named `calamo`, without templates of its own. To add it to your Rondine project
(0.0.17 or later), make a crate `calamo-app` in your workspace that depends on `calamo` and `rondine`. It has one line,
because the `rondine` command only builds apps from crates of the workspace:

```rust
pub use calamo::app;
```

Then add it in the deploy crate, as a private app:

```rust
Project::new()
    .app(shop::app())                  // App::new("shop").calls("calamo")
    .app(calamo_app::app().private())
```

[`examples/service-deploy`](https://github.com/aaaristo/calamo/blob/main/examples/service-deploy/src/main.rs) is such a project.

The calling app uploads a template, with sample data in `data.json`, and renders it:

```rust
let files = json!({ "files": {
    "main.typ":  "#let data = json(\"data.json\")\n= Invoice #data.number",
    "data.json": "{ \"number\": \"2027-0001\" }",
    "logo.png":  { "base64": "iVBORw0KGgo..." },
} });
ctx.app("calamo").put("/templates/shop.invoice").json(&files).await?.error_for_status()?;

// wait for the PDF
let pdf = ctx.app("calamo").post("/render/shop.invoice").json(&invoice).await?.error_for_status()?.body;
// or save it in a bucket, in the background
ctx.app("calamo").put("/documents/shop.invoice/2027-0042").json(&invoice).send_later().await?;
```

| Request | Answer |
|---|---|
| `PUT /templates/{name}` | Creates or replaces the template. It is rendered once with its `data.json`; if that fails, the answer is `422` with Typst's error and nothing changes |
| `GET /templates/{name}` | The template and its files. `?version=3` for an older one |
| `GET /templates` | All templates. `?prefix=shop.` filters |
| `DELETE /templates/{name}` | Deletes all its versions |
| `POST /render/{template}` | The PDF. `?version=3` uses an older version |
| `PUT /documents/{template}/{id}` | Saves the PDF, and says which version it was made with |

- Replacing a template keeps the old versions, the newest 50.
- A template has up to 2 MB in up to 32 files. A render may take 10 seconds; set `CALAMO_RENDER_SECONDS`
  for more. After that the caller gets an error, but the render can't be stopped and runs on in the
  background.
- A template sees only its own files: no network, no packages, no other template. It can use only
  Libertinus Serif.
- **All apps that call the same Calamo share the templates.** Each can read, replace and delete all of
  them. Put the app's name in front, as in `shop.invoice`, so that two apps don't use the same name.
- Upload only templates from people you trust. A template can use up the memory of an instance.

## Fonts

Libertinus Serif is built in. With the library, list other fonts, such as Japanese ones, and they are loaded when a document needs
them:

```sh
cargo install calamo-fonts
calamo-fonts templates https://example.com/v1.0/NotoSansJP-Regular.otf
```

To see the sample invoice, in a clone of this repository:

```sh
cargo run --release --example invoice -- invoice.pdf
```

## Development

Run the tests with `cargo test`. [`DESIGN.md`](https://github.com/aaaristo/calamo/blob/main/DESIGN.md) explains how it works and what comes next.

## License

Licensed under either the [Apache License 2.0](https://github.com/aaaristo/calamo/blob/main/LICENSE-APACHE) or the [MIT license](https://github.com/aaaristo/calamo/blob/main/LICENSE-MIT), at your
option. Unless you state otherwise, any contribution you submit is licensed the same way, without additional
terms. The Libertinus Serif fonts in `crates/calamo/fonts` have their own
[license](https://github.com/aaaristo/calamo/blob/main/crates/calamo/fonts/LICENSE.txt), the SIL Open Font License.
