"""Measures the Worker of this experiment. Start it with `wrangler dev --port 8791` first, or
deploy it and give its URL.

python3 measure.py native.pdf [https://...]    (native.pdf is written by `cargo run --release --example invoice -- native.pdf`)
"""
import http.client, json, sys, time
from urllib.parse import urlsplit
from pathlib import Path

data = json.loads((Path(__file__).parent / "../../templates/invoice/data.json").read_text())
url = urlsplit(sys.argv[2] if len(sys.argv) > 2 else "http://127.0.0.1:8791")
connect = http.client.HTTPSConnection if url.scheme == "https" else http.client.HTTPConnection
conn = connect(url.netloc, timeout=60)


def request(method, path, body=None):
    start = time.perf_counter()
    conn.request(method, path, json.dumps(body) if body else None, {"content-type": "application/json"})
    res = conn.getresponse()
    content = res.read()
    if res.status != 200:
        raise RuntimeError(f"{path}: {res.status} {content[:300]}")
    memory = int(res.getheader("x-memory-bytes") or 0) / 1e6
    return (time.perf_counter() - start) * 1000, memory, content


def summary(times):
    times = sorted(times)
    return f"median {times[len(times) // 2]:.0f} ms, p95 {times[int(len(times) * 0.95)]:.0f}, slowest {times[-1]:.0f}"


print(f"first request, without Typst: {request('GET', '/empty')[0]:.0f} ms")
ms, memory, _ = request("POST", "/render/invoice", data)
print(f"first render: {ms:.0f} ms, {memory:.1f} MB")
same = request("POST", "/fixed/invoice", data)[2] == Path(sys.argv[1]).read_bytes()
print(f"same bytes as the native render: {same}")
print("empty requests:", summary([request("GET", "/empty")[0] for _ in range(100)]))
results = [request("POST", "/render/invoice", {**data, "number": f"2027-{i:05}"}) for i in range(500)]
print("500 different invoices:", summary([r[0] for r in results]))
print(f"memory after 10: {results[9][1]:.1f} MB, after 500: {results[-1][1]:.1f} MB")
# Needs two fonts of 4.5 MB each, which the first request downloads.
japanese = {**data, "customer": {**data["customer"], "name": "株式会社さくら商事"}, "note": "お支払いの際は請求書番号をご記入ください。"}
ms, memory, pdf = request("POST", "/render/invoice", japanese)
print(f"Japanese: {ms:.0f} ms, {memory:.1f} MB, PDF of {len(pdf) / 1e3:.0f} KB")
results = [request("POST", "/render/invoice", {**japanese, "number": f"2027-{i:05}"}) for i in range(50)]
print("50 different Japanese invoices:", summary([r[0] for r in results]), f"ms, {results[-1][1]:.1f} MB")
# WASM memory never shrinks, so each size shows the highest use so far.
for lines in (99, 501, 999, 1500, 1800, 2100, 2400, 3000):
    try:
        ms, memory, pdf = request("POST", "/render/invoice", {**data, "lines": data["lines"] * (lines // 3)})
    except RuntimeError as e:
        print(f"{lines} lines: {e}")
        continue
    print(f"{lines} lines: {ms:.0f} ms, {memory:.1f} MB, PDF of {len(pdf) / 1e3:.0f} KB")
