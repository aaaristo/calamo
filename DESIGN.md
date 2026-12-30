# Calamo design

Status: draft, 2026-12-28. Steps 0 to 2 and 4 (section 10) are done, and step 3 on all four clouds: the
library and the service work. Code samples are sketches, not a final API. Points marked "to check" are assumptions.

## 1. Summary

Calamo makes PDFs such as invoices, reports and letters. You write a template once in
[Typst](https://typst.app), a typesetting language, and send it JSON. It runs as a
[Rondine](https://github.com/aaaristo/rondine) app, so it works the same on AWS, Azure, Google Cloud,
Cloudflare and locally, and costs nothing in compute while idle.

**For whom:** developers whose apps need documents, and who don't want to run a headless browser.

### Goals

1. The same template and data give the same PDF on every cloud.
2. A typical invoice takes well under a second once the function is warm (35 ms of CPU time on Cloudflare).
3. Templates can be written and previewed with the normal Typst tools, without Calamo.
4. Other apps can wait for a PDF, or ask for it and move on.

### Not in the first version

- Converting HTML to PDF
- Templates written by people you don't trust (section 7)
- Editing, merging or signing existing PDFs
- A web page for managing templates

## 2. A template

A template is a folder:

```text
templates/invoice/
  main.typ       the document
  data.json      sample data, also used for previews and tests
  logo.svg       anything the template uses
templates/fonts/       fonts for all templates (optional)
templates/packages/    Typst packages, such as preview/name/1.0.0/ (optional)
```

```typ
#let data = json("data.json")

= Invoice #data.number
Customer: #data.customer

#table(columns: 2,
  [*Item*], [*Price*],
  ..data.lines.map(l => (l.name, l.price)).flatten())
```

When Calamo renders it, the request's JSON takes the place of `data.json`. The template doesn't know the
difference, so `typst watch templates/invoice/main.typ` shows a live preview with the sample data.
With own fonts or packages, add `--font-path templates/fonts` or `--package-path templates/packages`.

## 3. Two ways to use it

**As a library, inside a Rondine app.** The simplest way when only one app needs PDFs:

```rust
let pdf: Bytes = calamo::render(&TEMPLATES, "invoice", &invoice, ctx.now())?;
```

**As a private service, called by other Rondine apps.** A small Rondine app around the library
(`examples/pdf`), always deployed with `Env::new().private()`:

```rust
static TEMPLATES: Templates = templates!("templates");

pub fn app() -> App {
    calamo::service("pdf", &TEMPLATES)
}
```

The calling app declares it with `App::new("shop").calls("pdf")`. Then it can wait for the PDF:

```rust
let pdf = ctx.app("pdf").post("/render/invoice").json(&invoice).await?.error_for_status()?.body;
```

or have it saved in the background and go on:

```rust
ctx.app("pdf").put("/documents/invoice/2026-0042").json(&invoice).send_later().await?;
// later
let link: Link = ctx.app("pdf").get("/documents/invoice/2026-0042/link").await?.error_for_status()?.json()?;
```

| Request | Answer |
|---|---|
| `POST /render/{template}` | The PDF. Nothing is stored |
| `PUT /documents/{template}/{id}` | Saves the PDF in Calamo's bucket and describes it |
| `GET /documents/{template}/{id}` | The saved PDF. `404` until it's ready, `422` with the reason if it failed |
| `GET /documents/{template}/{id}/link?seconds=900` | A temporary link, which works for everyone who has it |
| `DELETE /documents/{template}/{id}` | Deletes it |

- An answer can have a PDF of up to 4.5 MB, the limit on AWS. Larger ones must be saved and need a link.
- A caller waits 10 seconds by default. For long documents: `.timeout(60.seconds())`, up to 120.
- Links work although the service is private. On Cloudflare the private Worker answers nothing else to
  the internet.

## 4. Rendering

Typst is a Rust library. It asks its host for everything through one interface, `World`: the main file,
other files, fonts and today's date. Calamo answers from memory:

| Typst asks for | Calamo gives |
|---|---|
| `main.typ`, images | Files of the template, built into the program |
| `data.json` | The JSON of this request |
| Fonts | Libertinus Serif and `templates/fonts`, built into the program |
| Today's date | The time of the request, from Rondine |
| A package such as `@preview/...` | A copy in `templates/packages`. Nothing is downloaded while rendering |

So rendering uses no disk, no network and no system fonts.

**Same input, same PDF.** Fonts and the Typst version are fixed. The date that Typst writes
into the file comes from the request, and the document ID is computed from the content. Checked: a Mac
and a Worker give identical bytes.

**Memory.** Typst keeps results of earlier work to be faster next time. Calamo clears them
after every render, or a busy function would slowly fill its memory. That costs no speed, because the
data differs each time.

**Limits.** By default, 1 MB of JSON, 200 pages and 32 MB of loaded fonts. The page limit saves
no memory, because pages are counted after the layout.

### Fonts

Libertinus Serif is always there. It covers Latin, Greek and Cyrillic. An app adds its own fonts in
`templates/fonts`. A character that no font has is an error that names it and the line, because Typst
would print an empty box.

**Fonts loaded when needed.** Large fonts, such as Chinese and Japanese, are only listed in the app:

```sh
cargo run -p calamo-fonts -- templates https://example.com/v1.0/NotoSansJP-Regular.otf
```

writes the font's address, SHA-256, names and characters to `templates/fonts/index.json`: 41 KB for two
Japanese fonts of 9 MB. Then:

1. Typst chooses fonts from the built-in ones and the list. It can't wait for a download, so Calamo
   notes which listed fonts it asks for, loads those that are missing and renders again. If all are in
   memory, one render is enough.
2. The first time, a font is downloaded from its address and put in the bucket `calamo-fonts`. From then on
   it comes from there, so the address may disappear.
3. Its SHA-256 is checked every time. So a font only changes with a deployment, and the same input still
   gives the same PDF.
4. Up to 32 MB of fonts stay in memory (`Limits::font_bytes`). Those used least recently leave first.

- The service does this by itself. An app that uses the library registers the bucket and calls
  `render_with(&ctx, ..)` instead of `render`; in tests, `check_with`.
- A file can have up to 20 MB, Rondine's limit for downloads.
- A font without a public address can be built in, or uploaded to the bucket by hand, named by its SHA-256.
- The very first document with a new font waits for the download. If it takes longer than the caller waits,
  the call fails; on Cloudflare the work may be cut off too. Saving that document with `.send_later()` is safer.
- `typst watch` doesn't know the list. Install the font on your computer to preview it.

## 5. Saving in the background

Calamo has no queue of its own. `.send_later()` puts the call in the **calling** app's queue, and Rondine
retries it until Calamo answers with success. So a call isn't lost if Calamo is down, and one that keeps
failing ends in the caller's dead-letter queue, where its developers look.

- **The caller chooses the ID**, because a call sent later has no answer that could carry one.
- **Calls can arrive twice.** The same ID with the same data changes nothing. With other data it's a
  `409`, so a document never changes once it exists. To replace it, delete it first.
- **Data over 64 KB** doesn't fit in the queue. The caller can wait for the `PUT` instead, for example in
  a message handler or workflow step of its own.
- **Knowing when it's done:** ask for the document, or wait for the `PUT` in a message handler or
  workflow step, and go on there. Calamo can't call back, because it doesn't know its callers.
- **A mistake in the data** is retried too, up to 5 times in all. That is wasted but harmless.

Saved documents are deleted after 7 days. `CALAMO_KEEP_DAYS` in the environment changes that, to a number
of days or `forever`. All apps that may call the service can read all documents.

## 6. Errors

A missing field or a mistake in a template answers `422` with the file, the line and Typst's message:

```json
{ "error": "invoice/main.typ:4: dictionary does not contain key \"customer\"" }
```

## 7. Security

- **Templates are trusted code.** They are part of the program, written by its developers. Typst can't
  reach the network or the disk, but a bad template can use a lot of time and memory, and a running
  render can't be stopped from inside the function. Accepting templates from others needs real
  isolation, so it isn't in the first version.
- **Data isn't trusted.** Values are inserted as text and never run as Typst code. Templates must not
  pass data to `eval`, or use it as a file name: Typst remembers every name forever. The size of the JSON and the number of pages are limited.
- **Access:** the service is always private. Calamo itself lets in everyone; the cloud checks that the
  caller is an app that declares `.calls("pdf")`. Deployed without `.private()`, it would be open to
  the internet.
- Documents often contain personal data. Neither JSON nor PDFs are logged, and links expire.

## 8. What Rondine needs first

Nothing. Version 0.0.9 has what Calamo uses: calls between apps, private apps, longer timeouts and compressed
packages, without which AWS refuses the service. Files
that expire by themselves would replace the daily clean-up.

## 9. Testing

- **Samples:** `calamo::check` renders every template with its `data.json`, so a broken one fails the
  tests. An app calls it in a test of its own.
- **Pictures:** pages are compared with saved images, to notice changes after an update of Typst.
- **Same everywhere:** the same documents are rendered on every target and must be identical.
- **Load:** many renders in one process, to check that memory stays level.

## 10. Plan

| Step | Result | Done when |
|---|---|---|
| **0. Experiment** | One invoice rendered locally **and** in a Cloudflare Worker | It fits in 128 MB; size, start and render time are measured |
| 1. Library (done) | Templates, fonts, errors, limits | The sample invoice looks right, sample tests pass |
| 2. Service (done locally) | `/render`, saved documents, links, clean-up | Another app gets a PDF both ways |
| 3. First cloud (Cloudflare done) | A deployed service and a calling app | Both ways work, also if the service is down for a while |
| 4. Fonts from a bucket (done locally) | See section 4 | A Japanese invoice, within the memory of a Worker |
| 5. Clouds | All four targets | The same PDF everywhere, costs measured |

### Results of step 0

Measured on 2026-12-28 and 29, with the Worker in Cloudflare's local runtime on a Mac, then deployed
to Cloudflare for the test. `experiments/step0-worker` has the code.

| | Local | On Cloudflare | Cloudflare's limit |
|---|---|---|---|
| Worker size | 31.5 MB | the same | 64 MiB uncompressed |
| Start | about 25 ms | 25 to 29 ms | 1 s |
| CPU time of an invoice | – | 35 ms median, 217 ms at most | 10 ms on the free plan, 30 s on the paid one |
| Answer to an invoice, with the network | 12 ms | 103 ms median (an empty request: 53 ms) | |
| Memory, 500 invoices | 13 MB, level | 13 MB, level | 128 MB |
| Invoice of 1,000 lines | 0.2 s, 58 MB | 2 s, 57 MB, 0.26 s of CPU | 128 MB |
| Invoice of 2,100 lines | 0.4 s, 108 MB | 2.7 s, 108 MB | 128 MB |

- **Typst fits in a Worker**, but needs the paid plan.
- The deployed Worker gives the same bytes as a native render on a Mac.
- **Memory limits the length of a document on Cloudflare**, not time. About 1,000 lines is safe, because
  requests share the memory and it never shrinks. Renders that took up to 148 MB still worked in the
  test, but Cloudflare can stop a Worker above 128 MB. Saving in the background has the same limit, so longer
  documents need another cloud.
- In the first minutes after the first deployment, some requests got a 404 with Cloudflare's error 1042.
  It didn't come back in more than 600 later renders. The likely cause is the new address still rolling
  out (not confirmed).

### Results of step 3

Measured on 2026-12-29: the private service and a small public app that calls it, both deployed to
Cloudflare with Rondine 0.0.7. `experiments/step3-cloud` has the code. After the first minutes, three
full runs passed without an error.

| | On Cloudflare |
|---|---|
| Waiting for an invoice, through the calling app | 164 to 299 ms median, 2 s at most; the very first took 6.9 s |
| Saved in the background | ready after 5 to 7 s, mostly time in the queue |
| Saving an invoice of 999 lines | 2 to 4 s |
| Worker size | 32 MB |

- A link works for everyone who has it, and stops working when the document is deleted. All other
  requests from the internet get a `404`.
- Error 1042 came back once, in the first minutes of the new calling app. So give a new `workers.dev` address
  some minutes before using it.
- Not tested yet: the service being down while calls wait. The other clouds follow below.

### Results of step 3 on AWS

The same two apps, on AWS Lambda (arm64, 512 MB) in `eu-north-1` on 2026-12-29. Both runs of `check.py` passed,
and everything was deleted afterwards.

**Deploying to AWS needs Rondine 0.0.9 or later.** Before, it sent the program uncompressed: 58 MB, over
Lambda's limit for uploads. Compressed it has 24 MB. The test used 0.0.7 with the same change; 0.0.9 itself
hasn't been tried on a cloud with Calamo.

| | Measured, from the test computer |
|---|---|
| Waiting for an invoice | 342 and 432 ms median in the two runs, 4.8 s slowest |
| The first call | 2.1 s |
| Saved in the background | visible after 0.4 to 1.1 s |
| Saving 999 lines | 1.1 to 4.2 s |
| Japanese invoice, fonts not in the bucket yet | 4.8 s |
| Japanese invoice again | 0.6 s |
| Waiting for 5,700 lines, a PDF of 4.3 MB | 34 s, measured once, cause unknown |
| Saving 6,600 lines, a PDF of 5.0 MB | 7.6 s; the link works, a direct answer is refused with 413 |

With the service blocked, a waiting call failed at once with 503. A background call was delivered 11 s
after the block was lifted. The highest memory use wasn't recorded.

### Results of step 3 on Google Cloud

The same two apps on Cloud Run (1 CPU, 512 MB) in `europe-west6` on 2026-12-30, deployed with Rondine 0.0.9.
Two full runs of `check.py` passed, and everything was deleted afterwards.

| | Measured, from the test computer |
|---|---|
| Waiting for an invoice | 201 and 205 ms median in the two runs, 4.2 s slowest |
| Saved in the background | visible after 0.7 to 3.1 s |
| Saving 999 lines | 1.0 to 1.7 s |
| Japanese invoice, fonts not in the bucket yet | 1.5 s |
| Japanese invoice again | 0.2 to 0.3 s |
| Waiting for 5,700 lines, a PDF of 4.3 MB | 20 s, measured once |
| Saving 6,600 lines, a PDF of 5.0 MB | 5.0 s; the link works, a direct answer is refused with 413 |
| 40 invoices of 999 lines at once | all arrived, the slowest after 23 s |

**A new calling app has to wait some minutes.** Google refused its calls with 403 until its new permission took
effect, almost two minutes after the deployment. Of four background calls sent meanwhile, three arrived later.
The fourth used up its 5 attempts in 63 seconds and went to the dead-letter queue. So on Google Cloud, an
outage of about a minute can already stop background calls for good; watch the dead-letter queue.

### Results of step 3 on Azure

The same two apps on Azure Functions (Flex Consumption, 2 GB) in `italynorth` on 2026-12-30, deployed with
Rondine 0.0.9. Three full runs of `check.py` passed, and everything was deleted afterwards.

| | Measured, from the test computer |
|---|---|
| Waiting for an invoice | 87 to 89 ms median in the three runs |
| The first call | 3.7 s |
| Saved in the background | visible after 14 s the first time, then 1.9 s |
| Saving 999 lines | 0.6 to 0.7 s |
| Japanese invoice, fonts not in the bucket yet | 1.0 s |
| Japanese invoice again | 0.1 s |
| Waiting for 5,700 lines, a PDF of 4.3 MB | 3.8 s, measured once |
| Saving 6,600 lines, a PDF of 5.0 MB | 2.7 s; the link works, a direct answer is refused with 413 |
| 40 invoices of 999 lines at once | all arrived, the slowest after 15 s |

With the service stopped for over two minutes, a waiting call failed at once with 403. Four background calls sent
meanwhile all arrived 18 s after it started again. Requests from the internet get a 401.

### Results of step 4

The sample template, unchanged, with a Japanese customer and two fonts of 4.5 MB each. Measured on
2026-12-29 in Cloudflare's local runtime, not on Cloudflare itself.

| | Measured |
|---|---|
| Memory with both fonts loaded | 32 MB (14 MB without) |
| Then an invoice of 1,000 lines | 67 MB |
| Japanese invoices, fonts loaded | 9 ms, the same as others |
| First one, with the download | 25 s on a slow connection |
| PDF | 35 KB; only the characters used are in it |

**Ten calls at once.** Since Rondine 0.0.9, Cloudflare handles up to 10 background calls at the same time, and
they can reach one Worker. Measured on 2026-12-30 with `experiments/step0-worker/parallel.py`, in the local
runtime:

| 10 calls at once | Memory of the Worker |
|---|---|
| Japanese invoices, fonts in the bucket | 24 MB |
| Japanese invoices, fonts not downloaded yet | 78 MB |
| Invoices of 999 lines | 67 MB, the same as one at a time |

Requests share one copy of each font. Before that, the second row took 115 MB. All of them download a new
font, though: on a slow connection, 7 of the 10 took longer than the 25 s that Worker allows. Background calls
are tried again, and then find the font in the bucket.

## 11. Risks

| Risk | Response |
|---|---|
| Too large or slow to start, mainly on Cloudflare | Not a problem on Cloudflare (step 0); every added font adds to the size |
| Typst is at 0.15 and changes between versions | Pin it; compare pages before every update; keep it behind our own API |
| Developers don't want to learn another template language | Good examples; previews without Calamo. |
| Very long documents exceed the time limit | The service allows 120 seconds; Rondine up to 225 |
| Very long documents exceed the memory on Cloudflare | Limit the size of the JSON and the pages per target; use another cloud |

## 12. Open questions

1. Must templates change without a deployment? Then they would live in a bucket, with versions.
2. Are archive (PDF/A) or electronic invoice formats needed? Typst supports some of them (to check).
