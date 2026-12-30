//! Deploys the test caller. Each environment takes its account from the variables in the README.

use rondine_deploy::{aws, azure, cloudflare, gcp, prelude::*};

fn main() {
    let account = std::env::var("TEST_ACCOUNT").unwrap_or_else(|_| "0".repeat(32));
    let key = std::env::var("TEST_KEY").unwrap_or_default();
    let env = Env::new()
        .var("TEST_KEY", &key)
        .target(cloudflare::target("edge").account(&account));
    let account = std::env::var("TEST_AWS_ACCOUNT").unwrap_or_else(|_| "0".repeat(12));
    let region = std::env::var("AWS_REGION").unwrap_or_else(|_| "eu-central-1".into());
    let profile = std::env::var("TEST_AWS_PROFILE").unwrap_or_else(|_| "default".into());
    let on_aws = Env::new().var("TEST_KEY", &key).target(
        aws::target("aws-main")
            .account(&account)
            .region(&region)
            .profile(&profile),
    );
    let project = std::env::var("TEST_GCP_PROJECT").unwrap_or_else(|_| "my-project".into());
    let region = std::env::var("TEST_GCP_REGION").unwrap_or_else(|_| "europe-west6".into());
    let on_gcp = Env::new()
        .var("TEST_KEY", &key)
        .target(gcp::target("gcp-main").project(&project).region(&region));
    let subscription = std::env::var("TEST_AZURE_SUBSCRIPTION")
        .unwrap_or_else(|_| "00000000-0000-0000-0000-000000000000".into());
    let tenant =
        std::env::var("TEST_AZURE_TENANT").unwrap_or_else(|_| "example.onmicrosoft.com".into());
    let region = std::env::var("TEST_AZURE_REGION").unwrap_or_else(|_| "italynorth".into());
    let on_azure = Env::new().var("TEST_KEY", &key).target(
        azure::target("azure-main")
            .tenant(&tenant)
            .subscription(&subscription)
            .region(&region),
    );
    rondine_deploy::run(
        shop::app(),
        Environments::new()
            .env("calamotest", env)
            .env("awstest", on_aws)
            .env("gcptest", on_gcp)
            .env("azuretest", on_azure),
    )
}
