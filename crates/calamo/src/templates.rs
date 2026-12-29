use crate::fonts::Fonts;
use crate::RenderError;
use std::sync::OnceLock;

/// Templates and everything they use, built into the program. Usually made with
/// [`templates!`](crate::templates).
///
/// | Path | What it is |
/// |---|---|
/// | `invoice/main.typ` | The template `invoice` |
/// | `invoice/data.json` | Its sample data, used by [`check`](crate::check) |
/// | `fonts/*.ttf`, `*.otf`, `*.ttc` | Fonts for all templates, besides Libertinus Serif |
/// | `fonts/index.json` | More fonts, loaded when needed; see [`render_with`](crate::render_with) |
/// | `packages/preview/name/1.0.0/` | The package `@preview/name:1.0.0` |
///
/// A template can also use files of other folders, such as `../shared/header.typ`.
#[derive(Debug)]
pub struct Templates {
    files: &'static [(&'static str, &'static [u8])],
    limits: Limits,
    fonts: OnceLock<Result<Fonts, String>>,
}

/// What a single render may use at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Size of the data, as JSON. Checked first, so it also limits the memory.
    pub data_bytes: usize,
    /// Pages of the document. Checked after the layout, so it doesn't save memory.
    pub pages: usize,
    /// Fonts of `fonts/index.json` that are in memory at the same time.
    pub font_bytes: usize,
}

impl Limits {
    pub const DEFAULT: Limits = Limits {
        data_bytes: 1_000_000,
        pages: 200,
        font_bytes: 32_000_000,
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
    pub(crate) fn fonts(&self) -> Result<&Fonts, RenderError> {
        let fonts = self.fonts.get_or_init(|| {
            let is_font = |path: &str| {
                let path = path.to_ascii_lowercase();
                path.starts_with("fonts/")
                    && [".ttf", ".otf", ".ttc"]
                        .iter()
                        .any(|end| path.ends_with(end))
            };
            let files = self
                .files
                .iter()
                .filter(|(path, _)| is_font(path))
                .map(|(_, contents)| *contents);
            Fonts::new(files, self.file("fonts/index.json"))
        });
        fonts.as_ref().map_err(|e| RenderError::Font(e.clone()))
    }
}
