# Step 3: one app calls the PDF service on every cloud

The private service is `examples/pdf`, and `shop` a public app that passes requests on to it, for those who know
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

On AWS, the environment is `awstest`. Set `TEST_AWS_ACCOUNT`, `TEST_AWS_PROFILE` and `AWS_REGION`, and give
`check.py` a `-` as the PDF URL, because the private service has none. It needs Rondine 0.0.9 or later.

On Google Cloud, it is `gcptest`, with `TEST_GCP_PROJECT` and `TEST_GCP_REGION`. Wait a few minutes after deploying
`shop`: until its permission takes effect, all calls get a 403.

On Azure, it is `azuretest`, with `TEST_AZURE_TENANT`, `TEST_AZURE_SUBSCRIPTION` and `TEST_AZURE_REGION`.
