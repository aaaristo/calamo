use crate::fonts::{Fonts, Found, Loaded};
use crate::{RenderError, Templates};
use rondine::Timestamp;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, PoisonError};
use time::OffsetDateTime;
use typst::diag::{FileError, FileResult, PackageError};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};

static LIBRARY: LazyLock<LazyHash<Library>> = LazyLock::new(|| LazyHash::new(Library::default()));

/// The files of one uploaded template, by their path in its folder.
pub(crate) type Files = BTreeMap<String, Bytes>;

/// Everything Typst can see during one render. All of it is in memory.
pub(crate) struct RenderWorld<'a> {
    templates: &'a Templates,
    /// Of an uploaded template. Then nothing else exists: no other template and no package.
    uploaded: Option<&'a Files>,
    /// Before the path in messages, so that an uploaded `main.typ` reads `invoice/main.typ`.
    prefix: String,
    main: FileId,
    data: FileId,
    json: Bytes,
    now: Option<OffsetDateTime>,
    fonts: &'a Fonts,
    loaded: &'a Loaded,
    /// The remote fonts Typst asked for, loaded or not.
    asked: Mutex<BTreeSet<usize>>,
}

fn file_id(path: &str) -> Option<FileId> {
    Some(RootedPath::new(VirtualRoot::Project, VirtualPath::new(path).ok()?).intern())
}

impl<'a> RenderWorld<'a> {
    pub fn new(
        templates: &'a Templates,
        template: &str,
        json: Bytes,
        now: Timestamp,
        loaded: &'a Loaded,
    ) -> Result<Self, RenderError> {
        let unknown = || RenderError::UnknownTemplate(template.to_owned());
        let main = format!("{template}/main.typ");
        // Checked before `file_id`, which remembers every path forever.
        templates.file(&main).ok_or_else(unknown)?;
        Ok(RenderWorld {
            templates,
            uploaded: None,
            prefix: String::new(),
            main: file_id(&main).ok_or_else(unknown)?,
            data: file_id(&format!("{template}/data.json")).ok_or_else(unknown)?,
            json,
            fonts: templates.fonts()?,
            loaded,
            asked: Mutex::default(),
            now: OffsetDateTime::from_unix_timestamp(now.as_millis().div_euclid(1000)).ok(),
        })
    }

    /// For an uploaded template `name`. Its `main.typ` is at the root, so no path leads out of it.
    /// The fonts are those of `templates`.
    pub fn uploaded(
        templates: &'a Templates,
        name: &str,
        files: &'a Files,
        json: Bytes,
        now: Timestamp,
        loaded: &'a Loaded,
    ) -> Result<Self, RenderError> {
        let unknown = || RenderError::UnknownTemplate(name.to_owned());
        if !files.contains_key("main.typ") {
            return Err(unknown());
        }
        Ok(RenderWorld {
            templates,
            uploaded: Some(files),
            prefix: format!("{name}/"),
            // The same two names for every uploaded template: Typst remembers each path forever.
            main: file_id("main.typ").ok_or_else(unknown)?,
            data: file_id("data.json").ok_or_else(unknown)?,
            json,
            fonts: templates.fonts()?,
            loaded,
            asked: Mutex::default(),
            now: OffsetDateTime::from_unix_timestamp(now.as_millis().div_euclid(1000)).ok(),
        })
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The remote fonts Typst asked for so far.
    pub fn asked(&self) -> BTreeSet<usize> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The creation date written into the PDF.
    pub fn pdf_timestamp(&self) -> Option<typst_pdf::Timestamp> {
        let t = self.now?;
        Datetime::from_ymd_hms(
            t.year(),
            t.month().into(),
            t.day(),
            t.hour(),
            t.minute(),
            t.second(),
        )
        .map(typst_pdf::Timestamp::new_utc)
    }
}

impl World for RenderWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &LIBRARY
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.fonts.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        let file = self.file(id)?;
        let text = std::str::from_utf8(&file).map_err(|_| FileError::InvalidUtf8)?;
        Ok(Source::new(id, text.to_owned()))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.data {
            return Ok(self.json.clone());
        }
        let path = id.get();
        let mut name = path.vpath().get_without_slash().to_owned();
        if let Some(files) = self.uploaded {
            if let VirtualRoot::Package(p) = path.root() {
                return Err(FileError::Package(PackageError::NotFound(p.clone())));
            }
            return files
                .get(&name)
                .cloned()
                .ok_or_else(|| FileError::NotFound(PathBuf::from(name)));
        }
        if let VirtualRoot::Package(p) = path.root() {
            let folder = format!("packages/{}/{}/{}", p.namespace, p.name, p.version);
            if self
                .templates
                .file(&format!("{folder}/typst.toml"))
                .is_none()
            {
                return Err(FileError::Package(PackageError::NotFound(p.clone())));
            }
            name = format!("{folder}/{name}");
        }
        self.templates
            .file(&name)
            .map(Bytes::new)
            .ok_or_else(|| FileError::NotFound(PathBuf::from(name)))
    }

    fn font(&self, index: usize) -> Option<Font> {
        match self.fonts.find(index, self.loaded) {
            Found::Font(font) => Some(font),
            Found::Remote(file, font) => {
                self.asked
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(file);
                font
            }
            Found::Unknown => None,
        }
    }

    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        let now = self.now?;
        let seconds = offset.map_or(0, |o| o.seconds() as i64);
        let day = now.checked_add(time::Duration::seconds(seconds))?;
        Datetime::from_ymd(day.year(), day.month().into(), day.day())
    }
}
