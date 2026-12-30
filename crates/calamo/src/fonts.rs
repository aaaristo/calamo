use crate::RenderError;
use rondine::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use typst::text::{Font, FontBook, FontInfo};
use typst::utils::LazyHash;

/// Libertinus Serif, Typst's default font. See `fonts/LICENSE.txt`.
static BUILT_IN: [&[u8]; 4] = [
    include_bytes!("../fonts/LibertinusSerif-Regular.otf"),
    include_bytes!("../fonts/LibertinusSerif-Bold.otf"),
    include_bytes!("../fonts/LibertinusSerif-Italic.otf"),
    include_bytes!("../fonts/LibertinusSerif-BoldItalic.otf"),
];

/// Where [`render_with`](crate::render_with) keeps the fonts of `fonts/index.json`. Register it with
/// `App::bucket::<calamo::FontFiles>()`; [`service`](crate::service) does so by itself.
#[derive(Bucket)]
#[bucket(name = "calamo-fonts")]
pub struct FontFiles;

/// A font that isn't built in. The `calamo-fonts` command writes them to `fonts/index.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteFont {
    /// Downloaded from here once, then kept in the bucket [`FontFiles`].
    pub url: String,
    /// So that the font can only change with the app.
    pub sha256: String,
    pub bytes: usize,
    /// Names, styles and characters of the fonts in the file, for Typst to choose from.
    pub faces: Vec<FontInfo>,
}

impl RemoteFont {
    /// Describes the font file `contents`. `None` if it isn't one.
    pub fn new(url: impl Into<String>, contents: Vec<u8>) -> Option<Self> {
        let (sha256, bytes) = (sha256(&contents), contents.len());
        let faces: Vec<FontInfo> = Font::iter(typst::foundations::Bytes::new(contents))
            .map(|f| f.info().clone())
            .collect();
        (!faces.is_empty()).then(|| RemoteFont {
            url: url.into(),
            sha256,
            bytes,
            faces,
        })
    }
}

/// The remote fonts one render can use, by their position in the index.
pub(crate) type Loaded = BTreeMap<usize, Vec<Font>>;

#[derive(Debug)]
pub(crate) struct Fonts {
    pub book: LazyHash<FontBook>,
    built_in: Vec<Font>,
    remote: Vec<RemoteFont>,
    /// The file and the position in it, for every remote font in `book`.
    faces: Vec<(usize, usize)>,
    /// Loaded remote fonts, the one used last at the end.
    cache: Mutex<Vec<(usize, Vec<Font>)>>,
}

pub(crate) enum Found {
    Font(Font),
    /// The remote file it's in.
    Remote(usize, Option<Font>),
    Unknown,
}

impl Fonts {
    /// The built-in fonts, those of `files` and those listed in `index`.
    pub fn new(
        files: impl Iterator<Item = &'static [u8]>,
        index: Option<&[u8]>,
    ) -> Result<Self, String> {
        let built_in: Vec<Font> = BUILT_IN
            .into_iter()
            .chain(files)
            .flat_map(|file| Font::iter(typst::foundations::Bytes::new(file)))
            .collect();
        let remote: Vec<RemoteFont> = match index {
            Some(json) => {
                serde_json::from_slice(json).map_err(|e| format!("fonts/index.json: {e}"))?
            }
            None => Vec::new(),
        };
        let mut book = FontBook::from_fonts(&built_in);
        let mut faces = Vec::new();
        for (file, font) in remote.iter().enumerate() {
            for (position, info) in font.faces.iter().enumerate() {
                book.push(info.clone());
                faces.push((file, position));
            }
        }
        Ok(Fonts {
            book: LazyHash::new(book),
            built_in,
            remote,
            faces,
            cache: Mutex::default(),
        })
    }

    pub fn find(&self, index: usize, loaded: &Loaded) -> Found {
        if let Some(font) = self.built_in.get(index) {
            return Found::Font(font.clone());
        }
        match self.faces.get(index - self.built_in.len()) {
            Some((file, position)) => Found::Remote(
                *file,
                loaded.get(file).and_then(|f| f.get(*position)).cloned(),
            ),
            None => Found::Unknown,
        }
    }

    pub fn names(&self, files: &BTreeSet<usize>) -> String {
        let names: BTreeSet<&str> = files
            .iter()
            .flat_map(|f| &self.remote[*f].faces)
            .map(|face| face.family.as_str())
            .collect();
        names.into_iter().collect::<Vec<_>>().join(", ")
    }

    fn cache(&self) -> MutexGuard<'_, Vec<(usize, Vec<Font>)>> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn cached(&self) -> Loaded {
        self.cache().iter().cloned().collect()
    }

    fn size(&self, files: impl IntoIterator<Item = usize>) -> usize {
        files.into_iter().map(|f| self.remote[f].bytes).sum()
    }

    /// Marks `used` as used last and forgets others, until `limit` leaves room for `more` bytes.
    fn make_room(&self, used: &BTreeSet<usize>, more: usize, limit: usize) {
        let mut cache = self.cache();
        cache.sort_by_key(|(file, _)| used.contains(file)); // keeps the order otherwise
        while self.size(cache.iter().map(|(f, _)| *f)) + more > limit
            && cache.first().is_some_and(|(f, _)| !used.contains(f))
        {
            cache.remove(0);
        }
    }

    /// Loads the files of `used` that `loaded` doesn't have. At most `limit` bytes of fonts stay in memory.
    pub async fn load(
        &self,
        ctx: &Ctx,
        used: &BTreeSet<usize>,
        loaded: &mut Loaded,
        limit: usize,
    ) -> Result<(), RenderError> {
        let bytes = self.size(used.iter().copied());
        if bytes > limit {
            return Err(RenderError::TooManyFonts { bytes, limit });
        }
        loaded.retain(|file, _| used.contains(file));
        for &file in used {
            if loaded.contains_key(&file) {
                continue;
            }
            let fonts = match self.shared(file) {
                Some(fonts) => fonts,
                None => {
                    self.make_room(used, self.remote[file].bytes, limit);
                    self.download(ctx, file).await.map_err(|e| {
                        rondine::error!(
                            ctx,
                            "font not loaded",
                            font = self.remote[file].url,
                            error = e.message()
                        );
                        RenderError::Font(format!(
                            "the font {} can't be loaded",
                            self.names(&BTreeSet::from([file]))
                        ))
                    })?
                }
            };
            loaded.insert(file, fonts);
        }
        Ok(())
    }

    /// The font, if a request has loaded it.
    fn shared(&self, file: usize) -> Option<Vec<Font>> {
        let cache = self.cache();
        let (_, fonts) = cache.iter().find(|(f, _)| *f == file)?;
        Some(fonts.clone())
    }

    /// Requests that run at the same time may all download a font, but only one copy stays in memory:
    /// on Cloudflare they share 128 MB.
    async fn download(&self, ctx: &Ctx, file: usize) -> Result<Vec<Font>> {
        let font = &self.remote[file];
        let files = ctx.bucket::<FontFiles>();
        let saved = files.try_get(font.sha256.as_str()).await?;
        if let Some(fonts) = self.shared(file) {
            return Ok(fonts);
        }
        let is_new = saved.is_none();
        let contents = match saved {
            Some(blob) => blob.bytes,
            None => {
                ctx.fetch(Method::GET, &font.url)
                    .timeout(Duration::from_secs(60))
                    .await?
                    .error_for_status()?
                    .body
            }
        };
        if let Some(fonts) = self.shared(file) {
            return Ok(fonts);
        }
        if sha256(&contents) != font.sha256 {
            return Err(Error::internal(
                "the file isn't the one in fonts/index.json: its SHA-256 differs",
            ));
        }
        let fonts: Vec<Font> =
            Font::iter(typst::foundations::Bytes::new(contents.clone())).collect();
        if fonts.len() != font.faces.len() {
            return Err(Error::internal(
                "the file has other fonts than fonts/index.json says",
            ));
        }
        {
            let mut cache = self.cache();
            match cache.iter().find(|(f, _)| *f == file) {
                Some((_, shared)) => return Ok(shared.clone()),
                None => cache.push((file, fonts.clone())),
            }
        }
        if is_new {
            files.put(&font.sha256, contents).await?;
        }
        Ok(fonts)
    }

    /// After a render: remembers what it used.
    pub fn used(&self, files: &BTreeSet<usize>, limit: usize) {
        if !self.remote.is_empty() {
            self.make_room(files, 0, limit);
        }
    }
}

fn sha256(contents: &[u8]) -> String {
    Sha256::digest(contents)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
