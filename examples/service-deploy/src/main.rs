//! A project with two apps: `store`, and the ready app of Calamo, to which it uploads its template
//! while both run. The account ID is a placeholder.

use rondine_deploy::{aws, local, prelude::*};

fn main() {
    rondine_deploy::run(
        Project::new()
            .app(store::app()) // App::new("store").calls("calamo")
            // Always private: Calamo lets in every caller, and the cloud only lets in apps that
            // declare `.calls("calamo")`. All of them share the templates.
            .app(calamo_app::app().private()),
        environments(),
    )
}

fn environments() -> Environments {
    Environments::new()
        .env("dev", Env::new().target(local::target()))
        .env(
            "prod",
            Env::new().target(
                aws::target("aws-main")
                    .account("111111111111")
                    .region("eu-west-1"),
            ),
        )
}
