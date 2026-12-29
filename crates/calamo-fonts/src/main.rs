//! Adds fonts to `fonts/index.json` of a templates folder:
//!
//! ```sh
//! calamo-fonts templates https://example.com/NotoSansJP-Regular.otf
//! ```
//!
//! The app then has only the names and characters of the font, and downloads the file when a document
//! needs it. Use an address whose file never changes, such as one with a version in it.

use calamo::RemoteFont;
use std::path::Path;
use std::process::{Command, ExitCode};

/// The most Rondine downloads on every cloud.
const MAX_BYTES: usize = 20 * 1024 * 1024;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((folder, urls)) = args.split_first().filter(|(_, urls)| !urls.is_empty()) else {
        eprintln!("usage: calamo-fonts <templates folder> <address of a font file>...");
        return ExitCode::FAILURE;
    };
    match add(Path::new(folder), urls) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn add(folder: &Path, urls: &[String]) -> Result<(), String> {
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let path = folder.join("fonts/index.json");
    let error = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let mut fonts: Vec<RemoteFont> = match std::fs::read(&path) {
        Ok(json) => serde_json::from_slice(&json).map_err(|e| error(&e))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(error(&e)),
    };
    for url in urls {
        let font = download(url)?;
        let faces: Vec<String> = font
            .faces
            .iter()
            .map(|f| {
                format!(
                    "{} {:?} {}",
                    f.family,
                    f.variant.style,
                    f.variant.weight.to_number()
                )
            })
            .collect();
        println!("{} ({:.1} MB)", faces.join(", "), font.bytes as f64 / 1e6);
        fonts.retain(|f| f.url != font.url && f.sha256 != font.sha256);
        fonts.push(font);
    }
    // One line per font, so that changes are easy to see in version control.
    let lines: Vec<String> = fonts
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<_, _>>()
        .map_err(|e| error(&e))?;
    std::fs::create_dir_all(folder.join("fonts")).map_err(|e| error(&e))?;
    std::fs::write(&path, format!("[\n{}\n]\n", lines.join(",\n"))).map_err(|e| error(&e))
}

fn download(url: &str) -> Result<RemoteFont, String> {
    if !url.starts_with("https://") {
        return Err(format!("{url}: the address must start with https://"));
    }
    let out = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--",
            url,
        ])
        .output();
    let out = out.map_err(|e| format!("cannot start curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{url}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    if out.stdout.len() > MAX_BYTES {
        return Err(format!(
            "{url}: larger than 20 MB, the most Calamo can load"
        ));
    }
    RemoteFont::new(url, out.stdout)
        .ok_or_else(|| format!("{url}: not a font file (TTF, OTF or TTC)"))
}
