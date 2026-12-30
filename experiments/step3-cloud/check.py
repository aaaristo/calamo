"""Calls the deployed PDF service through the shop: python3 check.py <shop URL> <pdf URL, or - if it has none> <key>"""
import http.client, json, sys, time, urllib.error, urllib.request
from pathlib import Path
from urllib.parse import urlsplit

shop, pdf, key = sys.argv[1:]
data = json.loads((Path(__file__).parent / "../../templates/invoice/data.json").read_text())
conn = http.client.HTTPSConnection(urlsplit(shop).netloc, timeout=120)
run = f"{int(time.time())}"


def call(method, path, body=None, later=False):
    start = time.perf_counter()
    conn.request("POST", "/pass", json.dumps({"method": method, "path": path, "data": body, "later": later}), {"content-type": "application/json", "x-test-key": key})
    res = conn.getresponse()
    return res.status, res.read(), (time.perf_counter() - start) * 1000


def plain(url):
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers={"user-agent": "calamo-test"}), timeout=60) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def expect(what, ok, detail=""):
    print("ok  " if ok else "FAIL", what, detail)


def lines(n):
    return {**data, "lines": data["lines"] * (n // 3)}


s, body, ms = call("POST", "/render/invoice", data)
expect("wait for the PDF", s == 200 and body.startswith(b"%PDF-"), f"{s} {len(body)} bytes {ms:.0f} ms {body[:200] if s != 200 else ''}")
times = sorted(call("POST", "/render/invoice", {**data, "number": str(i)})[2] for i in range(50))
print(f"     50 more: median {times[25]:.0f} ms, slowest {times[-1]:.0f}")

doc = f"/documents/invoice/{run}"
s, body, ms = call("PUT", doc, data, later=True)
expect("save later is accepted", s == 202, f"{s} {ms:.0f} ms {body[:200]}")
start = time.time()
while (r := call("GET", doc))[0] == 404 and time.time() - start < 60:
    time.sleep(0.5)
expect("saved in the background", r[0] == 200 and r[1].startswith(b"%PDF-"), f"{r[0]} after {time.time() - start:.1f} s")
s, body, _ = call("PUT", doc, data)
expect("saving again changes nothing", s == 200, f"{s}")
s, body, _ = call("PUT", doc, {**data, "note": "x"})
expect("other data under the same ID is refused", s == 409, f"{s}")

s, body, _ = call("GET", doc + "/link?seconds=60")
link = json.loads(body)["url"] if s == 200 else ""
expect("link", s == 200, f"{s} {body[:200] if s != 200 else ''}")
s2, file = plain(link) if link else (0, b"")
expect("link works without access to the service", s2 == 200 and file == r[1], f"{s2} {len(file)} bytes")
expect("a changed link doesn't", plain(link[:-3] + "abc")[0] in (400, 403, 404) if link else False)
if pdf != "-":
    s3, body = plain(pdf + doc)
    expect("the service is closed to the internet", s3 in (401, 403, 404) and not body.startswith(b"%PDF"), f"{s3}")

s, body, _ = call("POST", "/render/invoice", {k: v for k, v in data.items() if k != "customer"})
expect("a mistake is explained", s == 422 and b"main.typ:45" in body, f"{s}")
s, body, ms = call("PUT", f"/documents/invoice/{run}-long", lines(999))
expect("save 999 lines", s == 201, f"{s} {ms:.0f} ms {body[:200]}")
s, body, _ = call("PUT", f"/documents/invoice/{run}-late", lines(300), later=True)
expect("save 300 lines later", s == 202, f"{s} {body[:200]}")
expect("delete", call("DELETE", doc)[0] == 204 and call("GET", doc)[0] == 404)
expect("a deleted file's link stops working", plain(link)[0] == 404 if link else False)

japanese = {**data, "customer": {**data["customer"], "name": "株式会社さくら商事"}, "note": "お支払いの際は請求書番号をご記入ください。"}
for what in ("a Japanese invoice, fonts not loaded", "again"):
    s, body, ms = call("POST", "/render/invoice", japanese)
    expect(what, s == 200 and body.startswith(b"%PDF-"), f"{s} {len(body)} bytes {ms:.0f} ms {body[:200] if s != 200 else ''}")
