"""Sends 10 requests at once, as background calls arrive on Cloudflare. Start a new
`wrangler dev --port 8791` first: WASM memory never shrinks, so each line shows the highest use so far.
"""
import http.client, json, sys, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

data = json.loads((Path(__file__).parent / "../../templates/invoice/data.json").read_text())
japanese = {**data, "customer": {**data["customer"], "name": "株式会社さくら商事"}, "note": "お支払いの際は請求書番号をご記入ください。"}


def request(body):
    conn = http.client.HTTPConnection("127.0.0.1:8791", timeout=110)
    conn.request("POST", "/render/invoice", json.dumps(body), {"content-type": "application/json"})
    res = conn.getresponse()
    content = res.read()
    return res.status, int(res.getheader("x-memory-bytes") or 0) / 1e6, content


def together(name, body, count=10):
    start = time.perf_counter()
    with ThreadPoolExecutor(count) as pool:
        results = list(pool.map(request, [{**body, "number": f"P-{i}"} for i in range(count)]))
    ok = sum(status == 200 and pdf.startswith(b"%PDF-") for status, _, pdf in results)
    print(f"{name}: {ok} of {count} ok, {time.perf_counter() - start:.1f} s, {max(r[1] for r in results):.1f} MB", flush=True)
    for status, _, content in results:
        if status != 200:
            print("  ", status, content[:200])
            break


together("Japanese, fonts not loaded", japanese)
together("Japanese again", japanese)
for lines in (99, 501, 999):
    together(f"{lines} lines", {**data, "lines": data["lines"] * (lines // 3)})
