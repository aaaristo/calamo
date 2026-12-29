//! Deploys the test caller to the Cloudflare account in `TEST_ACCOUNT`, or the AWS account in `TEST_AWS_ACCOUNT`; `TEST_KEY` opens it.

use rondine_deploy::{aws, cloudflare, prelude::*};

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
    rondine_deploy::run(
        shop::app(),
        Environments::new()
            .env("calamotest", env)
            .env("awstest", on_aws),
    )
}
