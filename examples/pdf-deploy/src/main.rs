//! Where the pdf example runs. The account ID is a placeholder.

use rondine_deploy::{aws, local, prelude::*};

fn main() {
    rondine_deploy::run(pdf::app(), environments())
}

fn environments() -> Environments {
    Environments::new()
        .env("dev", Env::new().target(local::target()))
        // Always private: Calamo lets in every caller, and the cloud only lets in apps that declare
        // `.calls("pdf")`.
        .env(
            "prod",
            Env::new().private().target(
                aws::target("aws-main")
                    .account("111111111111")
                    .region("eu-west-1"),
            ),
        )
}
