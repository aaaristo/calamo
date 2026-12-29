use typst::foundations::Bytes;
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;

/// Libertinus Serif, Typst's default font. See `fonts/LICENSE.txt`.
static BUILT_IN: [&[u8]; 4] = [
    include_bytes!("../fonts/LibertinusSerif-Regular.otf"),
    include_bytes!("../fonts/LibertinusSerif-Bold.otf"),
    include_bytes!("../fonts/LibertinusSerif-Italic.otf"),
    include_bytes!("../fonts/LibertinusSerif-BoldItalic.otf"),
];

#[derive(Debug)]
pub(crate) struct Fonts {
    pub book: LazyHash<FontBook>,
    pub fonts: Vec<Font>,
}

impl Fonts {
    /// The built-in fonts and those of `files`.
    pub fn new(files: impl Iterator<Item = &'static [u8]>) -> Self {
        let fonts: Vec<Font> = BUILT_IN
            .into_iter()
            .chain(files)
            .flat_map(|file| Font::iter(Bytes::new(file)))
            .collect();
        Fonts {
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
        }
    }
}
