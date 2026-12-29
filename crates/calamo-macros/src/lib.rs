//! The `templates!` macro of `calamo`. Use it as `calamo::templates!`.

use proc_macro::TokenStream;
use std::path::Path;

/// Builds a folder of templates into the program: `templates!("templates")`.
///
/// The path starts at the folder of the crate's `Cargo.toml`. Hidden files are left out.
#[proc_macro]
pub fn templates(input: TokenStream) -> TokenStream {
    match expand(&input.to_string()) {
        Ok(code) => code.parse().expect("generated code is valid"),
        Err(message) => format!("compile_error!({message:?})")
            .parse()
            .expect("generated code is valid"),
    }
}

fn expand(input: &str) -> Result<String, String> {
    let folder = input
        .trim()
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .filter(|s| !s.contains(['"', '\\']))
        .ok_or("expected a folder, such as templates!(\"templates\")")?;
    let crate_folder = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let root = Path::new(&crate_folder).join(folder);
    let mut files = Vec::new();
    collect(&root, "", &mut files)?;
    if files.is_empty() {
        return Err(format!("{} has no files", root.display()));
    }
    // Sorted, so that every computer builds the same program.
    files.sort();
    let entries: String = files
        .iter()
        .map(|(name, path)| format!("({name:?}, include_bytes!({path:?}) as &[u8]),"))
        .collect();
    Ok(format!("::calamo::Templates::new(&[{entries}])"))
}

fn collect(folder: &Path, prefix: &str, files: &mut Vec<(String, String)>) -> Result<(), String> {
    let error = |e: std::io::Error| format!("{}: {e}", folder.display());
    for entry in std::fs::read_dir(folder).map_err(error)? {
        let path = entry.map_err(error)?.path();
        let utf8 = || format!("{}: the name isn't UTF-8", path.display());
        let file_name = path.file_name().and_then(|n| n.to_str()).ok_or_else(utf8)?;
        if file_name.starts_with('.') {
            continue;
        }
        let name = format!("{prefix}{file_name}");
        if path.is_dir() {
            collect(&path, &format!("{name}/"), files)?;
        } else {
            files.push((name, path.to_str().ok_or_else(utf8)?.to_owned()));
        }
    }
    Ok(())
}
