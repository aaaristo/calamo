//! Deploys the test caller to the Cloudflare account in `TEST_ACCOUNT`; `TEST_KEY` opens it.

use rondine_deploy::{cloudflare, prelude::*};

fn main() {
    let account = std::env::var("TEST_ACCOUNT").unwrap_or_else(|_| "0".repeat(32));
    let key = std::env::var("TEST_KEY").unwrap_or_default();
    let env = Env::new().var("TEST_KEY", &key).target(cloudflare::target("edge").account(&account));
    rondine_deploy::run(shop::app(), Environments::new().env("calamotest", env))
}
