# Calamo

Turns a template and some JSON into a PDF, in your own AWS, Azure, Google Cloud or Cloudflare account,
or on your laptop. No browser and no server to run. Built on
[Rondine](https://github.com/aaaristo/rondine) and [Typst](https://github.com/typst/typst). *Calamo* is
Italian for the hollow shaft of a feather, once cut to make a pen.

**Status: early.** The library and the service work locally; the service hasn't been deployed yet. Start with
[`DESIGN.md`](DESIGN.md).

Inside a Rondine app:

```rust
static TEMPLATES: Templates = templates!("templates");

let pdf = calamo::render(&TEMPLATES, "invoice", &invoice, ctx.now())?;
```

Or as a private service for other apps, see [`examples/pdf`](examples/pdf/src/lib.rs):

```rust
// wait for the PDF
ctx.app("pdf").post("/render/invoice").json(&invoice).await?;
// or save it in a bucket, in the background
ctx.app("pdf").put("/documents/invoice/2026-0042").json(&invoice).send_later().await?;
```

To see the sample invoice:

```sh
cargo run --release --example invoice -- invoice.pdf
```
