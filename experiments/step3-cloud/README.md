# Step 3: one app calls the PDF service on Cloudflare

`pdf` is the private service and `shop` a public app that passes requests on to it, for those who know
the key. The results are in [`DESIGN.md`](../../DESIGN.md), section 10.

```sh
export TEST_ACCOUNT=<Cloudflare account ID> TEST_KEY=$(openssl rand -hex 20)
rondine --deploy pdf-test-deploy up calamotest
rondine --deploy shop-test-deploy up calamotest
python3 check.py <shop URL> <pdf URL> $TEST_KEY

# afterwards: delete both with their data
rondine --deploy shop-test-deploy down calamotest --delete-data
rondine --deploy pdf-test-deploy down calamotest --delete-data
```
