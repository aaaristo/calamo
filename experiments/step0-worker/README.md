# Step 0: Typst in a Cloudflare Worker

A Rondine app that renders the sample invoice. The results are in [`DESIGN.md`](../../DESIGN.md),
section 10. It isn't part of the main workspace.

It needs `worker-build` 0.10.0, `wasm-bindgen` 0.2.131 and `wrangler`. Rondine installs its own copies
in a project's `.rondine/tools`.

```sh
# in the root of the repository
cargo run --release --example invoice -- native.pdf

# here
WASM_BINDGEN_BIN=path/to/wasm-bindgen worker-build --release
wrangler dev --port 8791
python3 measure.py ../../native.pdf     # in another terminal
```
