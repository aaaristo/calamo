//! Renders the sample invoice to a file, and measures it:
//! `cargo run --release --example invoice -- invoice.pdf [renders]`
use calamo::{render, templates, Templates};
use rondine::Timestamp;
use std::time::Instant;

static TEMPLATES: Templates = templates!("../../templates");

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "invoice.pdf".into());
    let renders: usize = args
        .next()
        .map_or(200, |n| n.parse().expect("a number of renders"));
    let mut data: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../../templates/invoice/data.json")).unwrap();
    let now = Timestamp::from_millis(1_798_416_000_000);

    let start = Instant::now();
    let pdf = render(&TEMPLATES, "invoice", &data, now).unwrap();
    println!("first render: {:?}, {} bytes", start.elapsed(), pdf.len());
    std::fs::write(&out, &pdf).unwrap();

    let mut times: Vec<_> = (0..renders)
        .map(|i| {
            data["number"] = format!("2027-{i:05}").into();
            let start = Instant::now();
            render(&TEMPLATES, "invoice", &data, now).unwrap();
            start.elapsed()
        })
        .collect();
    times.sort();
    if let Some(slowest) = times.last() {
        println!(
            "{renders} different invoices: median {:?}, slowest {slowest:?}",
            times[renders / 2]
        );
    }
}
