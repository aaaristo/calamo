//! Deploys the PDF service as a private service to the Cloudflare account in `TEST_ACCOUNT`, or the AWS account in `TEST_AWS_ACCOUNT`.

use rondine_deploy::{aws, cloudflare, prelude::*};

fn main() {
    let account = std::env::var("TEST_ACCOUNT").unwrap_or_else(|_| "0".repeat(32));
    let env = Env::new()
        .private()
        .target(cloudflare::target("edge").account(&account));
    let account = std::env::var("TEST_AWS_ACCOUNT").unwrap_or_else(|_| "0".repeat(12));
    let region = std::env::var("AWS_REGION").unwrap_or_else(|_| "eu-central-1".into());
    let profile = std::env::var("TEST_AWS_PROFILE").unwrap_or_else(|_| "default".into());
    let on_aws = Env::new().private().target(
        aws::target("aws-main")
            .account(&account)
            .region(&region)
            .profile(&profile),
    );
    rondine_deploy::run(
        pdf::app(),
        Environments::new()
            .env("calamotest", env)
            .env("awstest", on_aws),
    )
}
