//! Fonts fetched as a document asks for them.
//!
//! The fonts Typst ships with are ten megabytes, most of which a given
//! document never draws a glyph from. A program on disk does not notice; a
//! web page downloads them. Typst itself chooses a font by a catalogue
//! (each font's family, weight and the characters it covers) and reads the
//! font only to set text in it, so a page can bring the catalogue alone and
//! fetch each font the first time one is wanted:
//!
//! 1. Where the page is built, [`embedded`] is the fonts as files, to serve,
//!    and [`catalog`] their catalogue, to send with the page.
//! 2. In the page, a [`Shelf`] is made of the catalogue, and a typesetter
//!    sets in it ([`crate::pdf::Typesetter::shelved`]). It has the same
//!    fonts in the same order as any other, so it sets the same document.
//! 3. A document that wants a font the shelf has not got does not set: the
//!    error is a [`Missing`], and [`Shelf::wanted`] says which files to
//!    fetch. Given ([`Shelf::give`]), the document is set again. A font only
//!    turns out to be wanted once the one before it is read (a character the
//!    body's face lacks), so it may take more than one turn.
//!
//! A page whose fonts are missing is never handed out as though it were
//! whole. A file that cannot be had is given up ([`Shelf::lose`]): documents
//! set without it then, in whatever face is next, and their layouts say so
//! ([`crate::pdf::Layout::short`]).
//!
//! Three more things Typst has built in are files beside the fonts, wanted and
//! given as they are: the syntaxes that code is highlighted with
//! ([`SYNTAXES`], for code in a language it names), each language's
//! patterns for hyphenating it (`hyphen-en.bin`, for justified text in it),
//! and the models by which lines of Burmese, Khmer, Lao and Thai are broken
//! ([`SEGMENTS`], for text in one of them).
//!
//! Without the `highlight` feature a shelf cannot read the syntaxes: what can,
//! a module the program fetches when they are first wanted, say, is given with
//! [`highlight_by`](Shelf::highlight_by) before they are.
//!
//! What one program has on its shelf another can be given: its
//! [catalogue](Shelf::catalog) and the files [given](Shelf::given) to it.
//!
//! A program that sets only through a shelf does not link the embedded
//! fonts, syntaxes, patterns or models: nothing it calls reads them.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use typst::foundations::Bytes;
use typst::text::{Font, FontBook, FontInfo};
use typst::utils::LazyHash;
use typst_hyphenate::Lang;
use typst_kit::fonts::FontStore;

#[cfg(not(feature = "highlight"))]
pub use typst::text::RawHighlighter;
pub use typst::text::{RawPiece, RawSyntax};

/// The file of every syntax code is highlighted with.
pub const SYNTAXES: &str = "syntaxes.bin";

/// The file of the models lines of Burmese, Khmer, Lao and Thai are broken by.
pub const SEGMENTS: &str = "segments.bin";

/// The file of the patterns `lang` is hyphenated with.
fn patterns_of(lang: Lang) -> String {
    format!("hyphen-{}.bin", lang.code())
}

/// A file of the catalogue.
#[derive(Serialize, Deserialize)]
struct Entry {
    file: String,
    /// How many bytes it is: what is given of another length is not it.
    size: usize,
    /// The fonts in it, in its order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fonts: Vec<FontInfo>,
    /// What code calls the syntaxes in it by, in lowercase.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    syntaxes: BTreeSet<String>,
}

/// The fonts, the syntaxes, the hyphenation patterns and the line break models
/// Typst ships with, as files. The fonts: each one's name, by its PostScript
/// name (`LibertinusSerif-Regular.otf`), and its bytes. In the order a
/// document finds them in.
#[cfg(feature = "highlight")]
pub fn embedded() -> Vec<(String, Vec<u8>)> {
    crate::typst_world::embedded()
        .into_iter()
        .map(|(font, info)| {
            let name = font
                .post_script_name()
                .unwrap_or_else(|| format!("{}-{:?}", info.family, info.variant));
            let data = font.data().to_vec();
            let kind = if data.starts_with(b"OTTO") {
                "otf"
            } else {
                "ttf"
            };
            (format!("{name}.{kind}"), data)
        })
        .chain([
            (SYNTAXES.to_owned(), RawSyntax::embedded().to_dump()),
            (SEGMENTS.to_owned(), typst::text::SEGMENTS.to_vec()),
        ])
        .chain(Lang::ALL.map(|l| (patterns_of(l), l.patterns().to_vec())))
        .collect()
}

/// The catalogue of `files`, each a name and its bytes, as JSON: what
/// [`Shelf::new`] reads. A font earlier in it is found before a later one.
#[cfg(feature = "highlight")]
pub fn catalog<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> String {
    let entries: Vec<Entry> = files
        .into_iter()
        .map(|(file, data)| Entry {
            file: file.to_owned(),
            size: data.len(),
            syntaxes: (file == SYNTAXES)
                .then(|| RawSyntax::from_dump(data))
                .flatten()
                .map(|s| s.tokens().collect())
                .unwrap_or_default(),
            fonts: Font::iter(Bytes::new(data.to_vec()))
                .map(|f| f.info().clone())
                .collect(),
        })
        .collect();
    serde_json::to_string(&entries).expect("a font's info is JSON")
}

/// Fonts known by their catalogue, each read once it is given. Cheap to
/// clone, every clone the same shelf.
#[derive(Clone)]
pub struct Shelf(Arc<Inner>);

struct Inner {
    /// As it was read.
    catalog: String,
    book: LazyHash<FontBook>,
    files: Vec<String>,
    /// Their lengths.
    sizes: Vec<usize>,
    /// What code calls the syntaxes by.
    syntaxes: BTreeSet<String>,
    /// Each font's file, and its place in it, by its index in the book.
    places: Vec<(usize, u32)>,
    state: Mutex<State>,
}

struct State {
    /// Each file's, by its index.
    files: Vec<File>,
    /// Each font's, once its file is given.
    fonts: Vec<Option<Font>>,
    /// The syntaxes, once theirs is.
    syntaxes: Option<RawSyntax>,
    /// What highlights code by them.
    #[cfg(not(feature = "highlight"))]
    highlighter: Option<RawHighlighter>,
    /// The bytes of the files given that are not fonts.
    data: HashMap<usize, Bytes>,
}

#[derive(Clone, Copy, PartialEq)]
enum File {
    /// Not given, nor asked for.
    Away,
    /// Not given, and a document wants it.
    Wanted,
    Given,
    /// Not to be had.
    Lost,
}

impl Shelf {
    /// A shelf of the fonts in `catalog` ([`catalog`]), none of them given.
    pub fn new(catalog: &str) -> Result<Shelf> {
        let entries: Vec<Entry> =
            serde_json::from_str(catalog).context("reading the fonts' catalogue")?;
        let mut book = FontBook::new();
        let mut files = Vec::new();
        let mut sizes = Vec::new();
        let mut syntaxes = BTreeSet::new();
        let mut places = Vec::new();
        for (at, entry) in entries.into_iter().enumerate() {
            files.push(entry.file);
            sizes.push(entry.size);
            syntaxes.extend(entry.syntaxes);
            for (index, info) in (0..).zip(entry.fonts) {
                book.push(info);
                places.push((at, index));
            }
        }
        let state = State {
            files: vec![File::Away; files.len()],
            fonts: vec![None; places.len()],
            syntaxes: None,
            #[cfg(not(feature = "highlight"))]
            highlighter: None,
            data: HashMap::new(),
        };
        Ok(Shelf(Arc::new(Inner {
            catalog: catalog.to_owned(),
            book: LazyHash::new(book),
            files,
            sizes,
            syntaxes,
            places,
            state: Mutex::new(state),
        })))
    }

    /// What highlights code by the [`SYNTAXES`] this shelf is given from here
    /// on, having been given them itself.
    #[cfg(not(feature = "highlight"))]
    pub fn highlight_by(&self, highlighter: RawHighlighter) {
        self.state().highlighter = Some(highlighter);
    }

    #[cfg(feature = "highlight")]
    fn read_syntaxes(&self, dump: &[u8]) -> Option<RawSyntax> {
        RawSyntax::from_dump(dump)
    }

    #[cfg(not(feature = "highlight"))]
    fn read_syntaxes(&self, _: &[u8]) -> Option<RawSyntax> {
        self.state().highlighter.map(RawSyntax::by)
    }

    /// Put `file`'s bytes on the shelf: whether it is in the catalogue and
    /// they are its. One that does not read is [lost](Self::lose).
    pub fn give<T>(&self, file: &str, data: T) -> bool
    where
        T: AsRef<[u8]> + Send + Sync + 'static,
    {
        let Some(at) = self.at(file) else {
            return false;
        };
        let data = Bytes::new(data);
        let mut whole = data.len() == self.0.sizes[at];
        // Read before the shelf is held: they are a megabyte.
        let syntaxes = (whole && file == SYNTAXES).then(|| self.read_syntaxes(&data));
        let mut state = self.state();
        if let Some(read) = syntaxes {
            whole = read.is_some();
            state.syntaxes = read;
        }
        if whole && !self.0.places.iter().any(|&(of, _)| of == at) {
            state.data.insert(at, data.clone());
        }
        for (slot, &(of, index)) in state.fonts.iter_mut().zip(&self.0.places) {
            if of == at && whole {
                *slot = Font::new(data.clone(), index);
                whole &= slot.is_some();
            }
        }
        state.files[at] = if whole { File::Given } else { File::Lost };
        whole
    }

    /// The bytes of `file`, given and not a font: for a program that reads it
    /// too. `None` until it is, and wanted from here on.
    pub fn read(&self, file: &str) -> Option<Bytes> {
        self.data(self.at(file)?, &Mutex::default())
    }

    /// The catalogue it was made of.
    pub fn catalog(&self) -> &str {
        &self.0.catalog
    }

    /// The files given, each its name and its bytes, in the catalogue's order.
    pub fn given(&self) -> Vec<(String, Bytes)> {
        let state = self.state();
        let bytes = |at: usize| {
            state.data.get(&at).cloned().or_else(|| {
                let font = self.0.places.iter().position(|&(of, _)| of == at)?;
                Some(state.fonts[font].as_ref()?.data().clone())
            })
        };
        (self.0.files.iter().enumerate())
            .filter(|&(at, _)| state.files[at] == File::Given)
            .filter_map(|(at, name)| Some((name.clone(), bytes(at)?)))
            .collect()
    }

    /// Whether [`SYNTAXES`] has one that code calls `lang`.
    pub fn highlights(&self, lang: &str) -> bool {
        self.0.syntaxes.contains(&lang.to_lowercase())
    }

    /// Give up on `file`: documents that want it are set without it.
    pub fn lose(&self, file: &str) {
        if let Some(at) = self.at(file) {
            let mut state = self.state();
            if state.files[at] != File::Given {
                state.files[at] = File::Lost;
            }
        }
    }

    /// Want the files given up again, where a document asks for them: the
    /// network is back.
    pub fn retry(&self) {
        for file in &mut self.state().files {
            if *file == File::Lost {
                *file = File::Away;
            }
        }
    }

    /// The files documents have asked for that are neither given nor lost.
    pub fn wanted(&self) -> Vec<String> {
        let state = self.state();
        self.0
            .files
            .iter()
            .zip(&state.files)
            .filter(|(_, s)| **s == File::Wanted)
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// The file at `at`, or a note of it in `missed`.
    fn data(&self, at: usize, missed: &Mutex<Missed>) -> Option<Bytes> {
        let mut state = self.state();
        let data = state.data.get(&at).cloned();
        if data.is_none() {
            state.miss(at, missed);
        }
        data
    }

    fn at(&self, file: &str) -> Option<usize> {
        self.0.files.iter().position(|f| f == file)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().expect("the shelf's lock")
    }
}

impl State {
    /// Note that a compile wanted the file at `at`, which is not given.
    fn miss(&mut self, at: usize, missed: &Mutex<Missed>) {
        let mut missed = missed.lock().expect("the missed files' lock");
        if self.files[at] == File::Lost {
            missed.lost = true;
        } else {
            self.files[at] = File::Wanted;
            missed.wanted.insert(at);
        }
    }
}

/// Where a world's fonts are, and its syntaxes, hyphenation patterns and line
/// break models.
pub(crate) enum Fonts {
    /// In the program or on its disk, read as they are asked for. What is in
    /// the program is named here alone, so that one with no such world does
    /// not have it.
    Read {
        store: FontStore,
        syntaxes: fn() -> Option<RawSyntax>,
        patterns: fn(Lang) -> &'static [u8],
        segments: fn() -> &'static [u8],
    },
    Shelf(Shelf),
}

/// The files one compile asked for and did not get, by their files' places
/// in the shelf.
#[derive(Default)]
pub(crate) struct Missed {
    wanted: BTreeSet<usize>,
    lost: bool,
}

impl Fonts {
    pub(crate) fn read(store: FontStore) -> Fonts {
        Fonts::Read {
            store,
            #[cfg(feature = "highlight")]
            syntaxes: || Some(RawSyntax::embedded()),
            #[cfg(not(feature = "highlight"))]
            syntaxes: || None,
            patterns: Lang::patterns,
            segments: || typst::text::SEGMENTS,
        }
    }

    /// The syntaxes for code in `lang`, or a note of them in `missed`.
    pub(crate) fn syntaxes(&self, lang: &str, missed: &Mutex<Missed>) -> Option<RawSyntax> {
        let shelf = match self {
            Fonts::Read { syntaxes, .. } => return syntaxes(),
            Fonts::Shelf(shelf) => shelf,
        };
        // With the feature, Typst highlights its own languages without asking.
        let typst = matches!(lang, "typ" | "typst" | "typc" | "typm");
        if !typst && !shelf.highlights(lang) {
            return None;
        }
        let at = shelf.at(SYNTAXES)?;
        let mut state = shelf.state();
        let syntaxes = state.syntaxes.clone();
        if syntaxes.is_none() {
            state.miss(at, missed);
        }
        syntaxes
    }

    /// The patterns for `lang`, or a note of them in `missed`.
    pub(crate) fn hyphenation(&self, lang: Lang, missed: &Mutex<Missed>) -> Option<Bytes> {
        match self {
            Fonts::Read { patterns, .. } => Some(Bytes::new(patterns(lang))),
            Fonts::Shelf(shelf) => shelf.data(shelf.at(&patterns_of(lang))?, missed),
        }
    }

    /// The line break models, or a note of them in `missed`.
    pub(crate) fn segments(&self, missed: &Mutex<Missed>) -> Option<Bytes> {
        match self {
            Fonts::Read { segments, .. } => Some(Bytes::new(segments())),
            Fonts::Shelf(shelf) => shelf.data(shelf.at(SEGMENTS)?, missed),
        }
    }

    pub(crate) fn book(&self) -> &LazyHash<FontBook> {
        match self {
            Fonts::Read { store, .. } => store.book(),
            Fonts::Shelf(shelf) => &shelf.0.book,
        }
    }

    /// The font at `index`, or a note of it in `missed`.
    pub(crate) fn font(&self, index: usize, missed: &Mutex<Missed>) -> Option<Font> {
        let shelf = match self {
            Fonts::Read { store, .. } => return store.font(index),
            Fonts::Shelf(shelf) => shelf,
        };
        let &(file, _) = shelf.0.places.get(index)?;
        let mut state = shelf.state();
        let font = state.fonts[index].clone();
        if font.is_none() {
            state.miss(file, missed);
        }
        font
    }

    /// What a compile that `missed` fonts comes to: an error naming those
    /// to fetch, or whether it was set without one that cannot be had.
    pub(crate) fn settle(&self, missed: &Mutex<Missed>) -> Result<bool> {
        let missed = missed.lock().expect("the missed fonts' lock");
        match self {
            Fonts::Shelf(shelf) if !missed.wanted.is_empty() => {
                let files = missed.wanted.iter().map(|&f| shelf.0.files[f].clone());
                Err(Missing(files.collect()).into())
            }
            _ => Ok(missed.lost),
        }
    }
}

/// A document was not set: it wants these files of its typesetter's
/// [`Shelf`], not given yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing(pub Vec<String>);

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fonts not here yet: {}", self.0.join(", "))
    }
}

impl std::error::Error for Missing {}

#[cfg(all(test, feature = "svg", feature = "language", feature = "highlight"))]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::pdf::{Layout, Typesetter};

    const PLAIN: &str = "Plain words.\n";
    const BOLD: &str = "Plain words, and *bold* ones.\n";
    const MATH: &str = "Plain words, and $x^2$.\n";
    const RUST: &str = "```rust\nfn main() { /* code */ }\n```\n";
    const GERMAN: &str = "#set text(lang: \"de\")\n#set par(justify: true)\n#set page(width: 5cm)\n\
                          Donaudampfschifffahrtsgesellschaft und Rechtsschutzversicherung.\n";

    fn shelf() -> (Shelf, Vec<(String, Vec<u8>)>) {
        let files = embedded();
        let json = catalog(files.iter().map(|(n, d)| (n.as_str(), d.as_slice())));
        (Shelf::new(&json).expect("a shelf"), files)
    }

    /// `typ` laid out through the words' route, as an editor does.
    fn lay_out(ts: &Typesetter, typ: &str) -> Result<Layout> {
        let words = crate::Words {
            typst: format!("#let {}(words) = [{typ}]\n", crate::typst_emit::TEMPLATE),
            words: Vec::new(),
            blocks: Vec::new(),
            files: Vec::new(),
            objects: Vec::new(),
        };
        ts.lay_out(&words, Path::new("."))
    }

    /// Set `typ`, giving what is wanted: the layout, and the files given,
    /// in turns.
    fn fetch(shelf: &Shelf, files: &[(String, Vec<u8>)], typ: &str) -> (Layout, Vec<Vec<String>>) {
        let ts = Typesetter::shelved(shelf.clone());
        let mut turns = Vec::new();
        loop {
            let error = match lay_out(&ts, typ) {
                Ok(layout) => return (layout, turns),
                Err(e) => e,
            };
            let missing = error.downcast::<Missing>().expect("only fonts missing");
            assert_eq!(missing.0, shelf.wanted());
            for name in &missing.0 {
                let (_, data) = files.iter().find(|(n, _)| n == name).expect("a file");
                assert!(shelf.give(name, data.clone()));
            }
            turns.push(missing.0);
            assert!(turns.len() < 10, "{turns:?}");
        }
    }

    #[test]
    fn every_file_has_a_name_of_its_own() {
        let names: BTreeSet<String> = embedded().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names.len(), embedded().len());
        for name in [
            "LibertinusSerif-Regular.otf",
            "DejaVuSansMono.ttf",
            SYNTAXES,
            SEGMENTS,
            "hyphen-en.bin",
        ] {
            assert!(names.contains(name), "{names:?}");
        }
    }

    #[test]
    fn a_document_wants_only_the_fonts_it_is_set_in() {
        let (shelf, files) = shelf();
        let (_, turns) = fetch(&shelf, &files, PLAIN);
        assert_eq!(turns, [["LibertinusSerif-Regular.otf"]]);
        let (_, turns) = fetch(&shelf, &files, BOLD);
        assert_eq!(turns, [["LibertinusSerif-Bold.otf"]]);
        // And none again, once given.
        let (_, turns) = fetch(&shelf, &files, BOLD);
        assert!(turns.is_empty());
        let (_, turns) = fetch(&shelf, &files, MATH);
        assert!(
            turns.iter().flatten().all(|f| f.contains("Math")),
            "{turns:?}"
        );
    }

    /// Setting first without a font does not spoil what is set with it,
    /// through Typst's own cache: the same pages as with every font there.
    #[test]
    fn a_shelf_sets_what_the_embedded_fonts_set() {
        let (shelf, files) = shelf();
        for typ in [
            PLAIN,
            BOLD,
            MATH,
            RUST,
            GERMAN,
            "`code`, _slanted_, and a heading\n= One",
        ] {
            let (layout, _) = fetch(&shelf, &files, typ);
            let all = lay_out(&Typesetter::new(), typ).expect("set in the embedded fonts");
            assert_eq!(layout.svg(), all.svg(), "{typ}");
            assert!(!layout.short() && !all.short());
        }
    }

    #[test]
    fn a_font_that_cannot_be_had_is_done_without_until_it_can() {
        let (shelf, files) = shelf();
        fetch(&shelf, &files, PLAIN);
        let ts = Typesetter::shelved(shelf.clone());
        assert!(lay_out(&ts, BOLD).is_err());
        shelf.lose("LibertinusSerif-Bold.otf");
        assert!(shelf.wanted().is_empty());
        let mut lost = lay_out(&ts, BOLD);
        // Whatever it falls back to may not be there either.
        while lost.is_err() {
            shelf.wanted().iter().for_each(|f| shelf.lose(f));
            lost = lay_out(&ts, BOLD);
        }
        assert!(lost.expect("set without it").short());
        shelf.retry();
        let (layout, turns) = fetch(&shelf, &files, BOLD);
        assert_eq!(turns[0], ["LibertinusSerif-Bold.otf"]);
        assert!(!layout.short());
    }

    #[test]
    fn a_file_that_is_no_font_is_lost() {
        let (shelf, _) = shelf();
        assert!(!shelf.give("LibertinusSerif-Regular.otf", b"<!doctype html>".to_vec()));
        assert!(!shelf.give("no such file", Vec::new()));
        let ts = Typesetter::shelved(shelf.clone());
        let _ = lay_out(&ts, PLAIN);
        assert!(
            !shelf
                .wanted()
                .contains(&"LibertinusSerif-Regular.otf".to_string())
        );
    }

    #[test]
    fn code_wants_the_syntaxes_if_they_have_its_language() {
        let (shelf, files) = shelf();
        fetch(&shelf, &files, "Plain, and `code`.\n");
        for plain in [
            "```\nnone\n```",
            "```mermaid\ngraph TD\n```",
            "```text\na\n```",
        ] {
            let (_, turns) = fetch(&shelf, &files, plain);
            assert!(turns.is_empty(), "{plain}: {turns:?}");
        }
        let (_, turns) = fetch(&shelf, &files, RUST);
        assert_eq!(turns, [[SYNTAXES]]);
        assert!(shelf.read(SYNTAXES).is_some());
        assert!(shelf.highlights("Rust") && shelf.highlights("rs"));
    }

    const THAI: &str = "#set page(width: 3cm)\nภาษาไทยภาษาไทยภาษาไทยภาษาไทยภาษาไทยภาษาไทย\n";

    /// And its lines are broken by them: without, there is nowhere in it to.
    #[test]
    fn text_with_no_spaces_wants_the_models_it_is_broken_by() {
        let (shelf, files) = shelf();
        let (layout, turns) = fetch(&shelf, &files, THAI);
        assert!(turns.iter().flatten().any(|f| f == SEGMENTS), "{turns:?}");
        let lines = |l: &Layout| {
            let page = l.pages().remove(0);
            let ys = page.glyphs.iter().map(|g| g.baseline as i64);
            ys.collect::<BTreeSet<_>>().len()
        };
        assert!(lines(&layout) > 1);
        let (shelf, files) = self::shelf();
        for (name, data) in files.into_iter().filter(|(n, _)| n != SEGMENTS) {
            shelf.give(&name, data);
        }
        shelf.lose(SEGMENTS);
        let plain = lay_out(&Typesetter::shelved(shelf), THAI).expect("set without");
        assert!(plain.short());
        assert_eq!(lines(&plain), 1);
    }

    /// A shelf made of another's catalogue and files sets as the other does,
    /// and wants no more.
    #[test]
    fn a_shelf_is_handed_on() {
        let (shelf, files) = shelf();
        let (layout, _) = fetch(&shelf, &files, RUST);
        let given = shelf.given();
        assert!(given.iter().any(|(n, _)| n == SYNTAXES));
        assert!(given.len() < files.len());
        let other = Shelf::new(shelf.catalog()).expect("a shelf");
        for (name, data) in given {
            assert!(other.give(&name, data), "{name}");
        }
        let again = lay_out(&Typesetter::shelved(other), RUST).expect("nothing wanted");
        assert_eq!(again.svg(), layout.svg());
    }

    #[test]
    fn justified_text_wants_the_patterns_of_its_language_alone() {
        let (shelf, files) = shelf();
        fetch(&shelf, &files, PLAIN);
        let (_, turns) = fetch(&shelf, &files, GERMAN);
        assert_eq!(turns, [["hyphen-de.bin"]]);
        let ts = Typesetter::shelved(shelf.clone());
        shelf.lose("hyphen-en.bin");
        let english = "#set par(justify: true)\nPlain words, again.\n";
        assert!(lay_out(&ts, english).expect("set without them").short());
    }
}
