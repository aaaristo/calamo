//! Where the ready app `calamo::app()` runs: other apps upload their templates to it while it runs.
//! The account ID is a placeholder.
//!
//! This deploys it alone, which works with Rondine 0.0.16. A later Rondine has projects with several
//! apps; there it is one line in the project's deploy crate, and needs no crate of its own:
//!
//! ```ignore
//! Project::new().app(shop::app()).app(calamo::app().private())
//! ```

use rondine_deploy::{aws, local, prelude::*};

fn main() {
    rondine_deploy::run(calamo::app(), environments())
}

fn environments() -> Environments {
    Environments::new()
        .env("dev", Env::new().target(local::target()))
        // Always private: Calamo lets in every caller, and the cloud only lets in apps that declare
        // `.calls("calamo")`. All of them share the templates.
        .env(
            "prod",
            Env::new().private().target(
                aws::target("aws-main")
                    .account("111111111111")
                    .region("eu-west-1"),
            ),
        )
}
