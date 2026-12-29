use crate::fonts::Fonts;
use std::sync::OnceLock;

/// Templates and everything they use, built into the program. Usually made with
/// [`templates!`](crate::templates).
///
/// | Path | What it is |
/// |---|---|
/// | `invoice/main.typ` | The template `invoice` |
/// | `invoice/data.json` | Its sample data, used by [`check`](crate::check) |
/// | `fonts/*.ttf`, `*.otf`, `*.ttc` | Fonts for all templates, besides Libertinus Serif |
/// | `packages/preview/name/1.0.0/` | The package `@preview/name:1.0.0` |
///
/// A template can also use files of other folders, such as `../shared/header.typ`.
#[derive(Debug)]
pub struct Templates {
    files: &'static [(&'static str, &'static [u8])],
    limits: Limits,
    fonts: OnceLock<Fonts>,
}

/// What a single render may use at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Size of the data, as JSON. The only limit that saves memory, as it's checked first.
    pub data_bytes: usize,
    /// Pages of the document. Checked after the layout, before the PDF is written.
    pub pages: usize,
}

impl Limits {
    pub const DEFAULT: Limits = Limits {
        data_bytes: 1_000_000,
        pages: 200,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Limits::DEFAULT
    }
}

impl Templates {
    pub const fn new(files: &'static [(&'static str, &'static [u8])]) -> Self {
        Templates {
            files,
            limits: Limits::DEFAULT,
            fonts: OnceLock::new(),
        }
    }

    /// Replaces the default [`Limits`].
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// The names of the templates: folders with a `main.typ`.
    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.files
            .iter()
            .filter_map(|(path, _)| path.strip_suffix("/main.typ"))
            .filter(|name| !name.contains('/'))
    }

    pub(crate) fn limits(&self) -> Limits {
        self.limits
    }

    pub(crate) fn file(&self, path: &str) -> Option<&'static [u8]> {
        self.files
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, contents)| *contents)
    }

    /// Read once, at the first render.
    pub(crate) fn fonts(&self) -> &Fonts {
        self.fonts.get_or_init(|| {
            let is_font = |path: &str| {
                let path = path.to_ascii_lowercase();
                path.starts_with("fonts/")
                    && [".ttf", ".otf", ".ttc"]
                        .iter()
                        .any(|end| path.ends_with(end))
            };
            Fonts::new(
                self.files
                    .iter()
                    .filter(|(path, _)| is_font(path))
                    .map(|(_, contents)| *contents),
            )
        })
    }
}
