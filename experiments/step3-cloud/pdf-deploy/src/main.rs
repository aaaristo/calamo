//! Deploys the PDF service as a private service to the Cloudflare account in `TEST_ACCOUNT`.

use rondine_deploy::{cloudflare, prelude::*};

fn main() {
    let account = std::env::var("TEST_ACCOUNT").unwrap_or_else(|_| "0".repeat(32));
    let env = Env::new().private().target(cloudflare::target("edge").account(&account));
    rondine_deploy::run(pdf::app(), Environments::new().env("calamotest", env))
}
