//! PDF output: compile the emitted Typst in-process.
//!
//! ── Why link the compiler instead of shelling out ──────────────────────────
//! Linking means `twig-export doc.md -o out.pdf` works from a single binary
//! with no `typst` on `PATH` and no version skew between what we emit and what
//! compiles it. The cost is a large dependency tree and a pinned Typst
//! version, which is why this whole module sits behind the `typeset` feature
//! (and what writes a PDF behind `write-pdf`; `pdf` is both, and more): the
//! AST→Typst mapping — all of the logic worth testing — builds and tests
//! without it.
//!
//! The `World` this compiles against — font loading, file resolution, the
//! reproducible-clock stub — is shared with the `html` backend; see
//! [`crate::typst_world`].
//!
//! ── Setting one document again and again ───────────────────────────────────
//! [`compile`] and [`compile_in`] read the system's fonts on every call,
//! which is most of the time a short document takes. A caller that sets
//! documents repeatedly, as an editor's live preview does, keeps a
//! [`Typesetter`]: the fonts are read once, and Typst's own memoization
//! makes a compile after a small edit cheaper still. With the `svg` feature
//! it also sets each page as an SVG, for a preview to draw.
//!
//! ── Pages an editor can draw on ────────────────────────────────────────────
//! [`Typesetter::lay_out`] sets a document from [`crate::render_words`]: the
//! source with holes, and the author's words, each made Typst content here
//! with a span into the document's own source. The [`Layout`] it answers is
//! one compile, as a PDF, as SVG pages, and as each page's [`Glyph`]s, every
//! one with the bytes of the source it was set from: what an editor needs to
//! put a caret on the page, or a click on the page into the text.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

#[cfg(feature = "write-pdf")]
use anyhow::anyhow;
use anyhow::{Result, bail};
use typst::comemo::Track;
use typst::diag::{At, SourceResult, Warned};
use typst::foundations::{Array, Context, Func, NativeElement, Value};
use typst::layout::{Frame, FrameItem, Point, Transform};
use typst::syntax::{FileId, RootedPath, Span, SpanKind, VirtualPath, VirtualRoot};
use typst::text::{RawContent, RawElem, TextElem};
use typst::{Features, World, WorldExt};
use typst_kit::fonts::FontStore;
use typst_layout::PagedDocument;

use crate::fonts::{Fonts, Shelf};
use crate::typst_emit::{TEMPLATE, Word};
pub use crate::typst_world::Packages;
use crate::typst_world::{ExportWorld, embedded, fonts};

/// Compile Typst source to PDF bytes, its relative paths (pictures)
/// resolved against the working directory.
#[cfg(feature = "write-pdf")]
pub fn compile(typ: &str) -> Result<Vec<u8>> {
    let world = ExportWorld::new(typ, Features::default());
    write(&checked(&world, typst::compile(&world))?)
}

/// Compile Typst source to PDF bytes, its relative paths resolved against
/// `root`: the folder of the document it was rendered from.
#[cfg(feature = "write-pdf")]
pub fn compile_in(typ: &str, root: &Path) -> Result<Vec<u8>> {
    let world = ExportWorld::rooted(typ, Features::default(), root);
    write(&checked(&world, typst::compile(&world))?)
}

/// What sets Typst source again and again: the fonts, read once when it is
/// made, and where it finds packages. Cheap to clone, and shared between
/// threads.
#[derive(Clone)]
pub struct Typesetter {
    fonts: Arc<Fonts>,
    packages: Packages,
    today: Option<typst::foundations::Datetime>,
}

impl Typesetter {
    /// A typesetter with the embedded fonts and the system's, read now, and
    /// the built-in templates.
    pub fn new() -> Self {
        Typesetter {
            fonts: Arc::new(Fonts::read(fonts())),
            packages: Packages::default(),
            today: None,
        }
    }

    /// A typesetter with the fonts on `shelf` and no others, and the
    /// built-in templates: for a page, which fetches each font the first
    /// time a document is set in it. Setting fails with a
    /// [`Missing`](crate::fonts::Missing) while one is to be fetched.
    pub fn shelved(shelf: Shelf) -> Self {
        Typesetter {
            fonts: Arc::new(Fonts::Shelf(shelf)),
            packages: Packages::default(),
            today: None,
        }
    }

    /// This typesetter, its `datetime.today()` the date `(year, month,
    /// day)`: for an editor, today's, which many templates date a document
    /// by when it gives no date. `None` for none, which makes asking an
    /// error.
    pub fn with_today(mut self, today: Option<(i32, u8, u8)>) -> Self {
        self.today = today.and_then(|(y, m, d)| typst::foundations::Datetime::from_ymd(y, m, d));
        self
    }

    /// This typesetter, setting in the faces of `files` (TrueType or
    /// OpenType, each its file's bytes) before the embedded ones and the
    /// system's: a host's own faces, which the system may not have (an
    /// iPhone has none of an app's), found first under their names.
    pub fn with_fonts(mut self, files: impl IntoIterator<Item = Vec<u8>>) -> Self {
        let mut store = FontStore::new();
        for file in files {
            store.extend(
                typst::text::Font::iter(typst::foundations::Bytes::new(file)).map(|font| {
                    let info = font.info().clone();
                    (font, info)
                }),
            );
        }
        store.extend(embedded());
        store.extend(typst_kit::fonts::system());
        self.fonts = Arc::new(Fonts::read(store));
        self
    }

    /// This typesetter, finding packages in `packages`.
    pub fn with_packages(mut self, packages: Packages) -> Self {
        self.packages = packages;
        self
    }

    /// Typst source as PDF bytes, its relative paths resolved against
    /// `root`, as [`compile_in`] sets it.
    #[cfg(feature = "write-pdf")]
    pub fn pdf(&self, typ: &str, root: &Path) -> Result<Vec<u8>> {
        write(&self.set(typ, root)?)
    }

    /// Typst source as one SVG document per page, its relative paths
    /// resolved against `root`. Each page is the size the PDF's is, in
    /// points, and draws its text as outlines, so it looks the same
    /// wherever it is drawn.
    #[cfg(feature = "svg")]
    pub fn svg(&self, typ: &str, root: &Path) -> Result<Vec<String>> {
        let document = self.set(typ, root)?;
        let opts = typst_svg::SvgOptions::default();
        Ok(document
            .pages()
            .iter()
            .map(|page| typst_svg::svg(page, &opts))
            .collect())
    }

    /// A document rendered by [`crate::render_words`], its relative paths
    /// resolved against `root`, laid out: the pages [`Self::pdf`] sets from
    /// [`crate::render`]'s source, with every glyph's place in the source
    /// the document was rendered from.
    pub fn lay_out(&self, words: &crate::Words, root: &Path) -> Result<Layout> {
        let world = self.world(&words.typst, root).with_files(&words.files);
        let file = source_file();
        let values: Array = words
            .words
            .iter()
            .map(|w| Value::Content(content(w, &words.blocks, file)))
            .collect();
        let value = Value::Array(values);
        let set = typst::compile_with::<PagedDocument>(&world, &|engine, module| {
            let template = module
                .scope()
                .get(TEMPLATE)
                .map(|b| b.read().clone())
                .ok_or("the source defines no template")
                .at(Span::detached())?
                .cast::<Func>()
                .at(Span::detached())?;
            Ok(template
                .call(engine, Context::none().track(), [value.clone()])?
                .display())
        });
        // Before any error of Typst's, which may be for want of the font.
        let short = world.settle()?;
        Ok(Layout {
            short,
            document: checked(&world, set)?,
            blocks: words.blocks.clone(),
            file,
            main: world.main_source().clone(),
            objects: words.objects.clone(),
        })
    }

    /// Set [`crate::templates::SAMPLE`] under `template` in each of
    /// `layouts`, light and dark, through the markup and through the words,
    /// and check the two set alike, with the sample's words where the
    /// sample has them: what makes a template one an editor can set and
    /// edit on. An error says what failed, where.
    #[cfg(feature = "write-pdf")]
    pub fn check(&self, template: &str, layouts: &[String]) -> Result<()> {
        use crate::templates::SAMPLE;
        let format = twig_markdown::format();
        let ext = crate::Extensions::default();
        let root = std::env::temp_dir();
        // The sample's own date, so a template that dates by today sets.
        let ts = self.clone().with_today(Some((2026, 10, 27)));
        let this = &ts;
        for layout in layouts {
            for dark in [false, true] {
                let at = || format!("{template}, {layout}{}", if dark { ", dark" } else { "" });
                let mut cfg = crate::config::Config::default();
                cfg.document.template = Some(template.into());
                cfg.document.layout = Some(layout.clone());
                cfg.document.dark = Some(dark);
                cfg.document.template_meta = Some(vec!["*".into()]);
                if layout == "reflow" {
                    cfg.document.page_width = Some("480pt".into());
                }
                let typst = crate::render(SAMPLE, format, &cfg, ext)?.typst;
                let markup = this
                    .pdf(&typst, &root)
                    .map_err(|e| anyhow!("{}: {e:#}", at()))?;
                let words = crate::render_words(crate::parse(SAMPLE, format, ext)?, SAMPLE, &cfg)?;
                let set = this
                    .lay_out(&words, &root)
                    .map_err(|e| anyhow!("{}: {e:#}", at()))?;
                if set.pdf()? != markup {
                    bail!("{}: the words set otherwise than the markup", at());
                }
                let mut named = 0;
                for g in set.pages().iter().flat_map(|p| &p.glyphs) {
                    let Some(r) = &g.source else { continue };
                    if g.text == OBJECT {
                        continue;
                    }
                    named += 1;
                    let byte = SAMPLE.get(r.clone()).unwrap_or_default();
                    if byte.to_lowercase() != g.text.to_lowercase() {
                        bail!("{}: a glyph {:?} is set from {byte:?}", at(), g.text);
                    }
                }
                if named < 100 {
                    bail!("{}: only {named} glyphs are the document's", at());
                }
            }
        }
        Ok(())
    }

    #[cfg(any(feature = "write-pdf", feature = "svg"))]
    fn set(&self, typ: &str, root: &Path) -> Result<PagedDocument> {
        let world = self.world(typ, root);
        let set = typst::compile(&world);
        world.settle()?;
        checked(&world, set)
    }

    fn world(&self, typ: &str, root: &Path) -> ExportWorld {
        ExportWorld::with_fonts(typ, Features::default(), root, Arc::clone(&self.fonts))
            .with_packages(self.packages.clone())
            .with_today(self.today)
    }
}

/// The file a word's span names: the document's own source, which Typst
/// never reads. A span into it is a raw range used as a pair: the start is
/// the top-level block the word is in, the end its offset from the block's
/// start. Counted from the block, a word's span stays the same while
/// another block is edited, and a span is part of what Typst's cache keys
/// an element's layout by.
fn source_file() -> FileId {
    let vpath = VirtualPath::new("twig-source").expect("a valid virtual path");
    RootedPath::new(VirtualRoot::Project, vpath).intern()
}

/// A word as Typst content, spanned to its place in the source: text, or
/// code with a span for each line.
fn content(w: &Word, blocks: &[usize], file: FileId) -> typst::foundations::Content {
    let span = |at: usize| {
        let block = blocks.partition_point(|&b| b <= at).saturating_sub(1);
        let from = blocks.get(block).copied().unwrap_or(0);
        Span::from_range(file, block..at - from)
    };
    let Some(code) = &w.code else {
        return TextElem::packed(w.text.as_str()).spanned(span(w.at));
    };
    let lines = w
        .text
        .split('\n')
        .zip(&code.lines)
        .map(|(line, &at)| (line.into(), span(at)))
        .collect();
    RawElem::new(RawContent::Lines(lines))
        .with_block(code.block)
        .with_lang(code.lang.as_deref().map(Into::into))
        .pack()
        .spanned(span(w.at))
}

/// One compile of a document: its pages, and where each glyph came from.
pub struct Layout {
    /// See [`Layout::short`].
    short: bool,
    document: PagedDocument,
    blocks: Vec<usize>,
    file: FileId,
    /// The generated source, and the objects marked in it
    /// ([`crate::Words::objects`]).
    main: typst::syntax::Source,
    objects: Vec<crate::Object>,
}

/// The text of an object's glyph: the object replacement character.
pub const OBJECT: &str = "\u{FFFC}";

/// A laid-out page's size and glyphs, in points from its top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    pub glyphs: Vec<Glyph>,
}

/// A glyph as laid out: where it is on its page, in points from the page's
/// top left, and the bytes of the source it was set from. `source` is
/// `None` for what Typst draws itself (a bullet, a footnote's number, a
/// page number) or a template's own text.
///
/// An object ([`crate::Words::objects`]: a picture, a host's room, a
/// formula) is one glyph, [`OBJECT`], as wide as the object and, over and
/// under its baseline, as tall, set from all of the object's bytes: a caret
/// stands on either side of it, as of a letter. Its baseline is its bottom,
/// but a formula's, which is the formula's own.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    /// The left of the glyph's advance.
    pub x: f64,
    pub baseline: f64,
    /// The glyph's advance.
    pub width: f64,
    /// The face's ascender and descender at this size, above and below the
    /// baseline: the height a caret beside the glyph is drawn.
    pub ascent: f64,
    pub descent: f64,
    /// The text the glyph draws: one character, or several for a ligature.
    pub text: String,
    pub source: Option<Range<usize>>,
}

impl Layout {
    /// Whether it was set without a font it wanted, given up as not to be
    /// had ([`Shelf::lose`]): the same document, set again, may not look
    /// like this.
    pub fn short(&self) -> bool {
        self.short
    }

    /// The pages as PDF bytes.
    #[cfg(feature = "write-pdf")]
    pub fn pdf(&self) -> Result<Vec<u8>> {
        write(&self.document)
    }

    /// Each page as an SVG document, as [`Typesetter::svg`] sets it.
    #[cfg(feature = "svg")]
    pub fn svg(&self) -> Vec<String> {
        let opts = typst_svg::SvgOptions::default();
        self.document
            .pages()
            .iter()
            .map(|page| typst_svg::svg(page, &opts))
            .collect()
    }

    /// Each page cut into tiles, a block's each ([`crate::tiles`]).
    pub fn tiles(&self) -> Vec<crate::tiles::Tile> {
        crate::tiles::tiles(&self.document, &|span| self.block(span))
    }

    /// The top-level block `span` names, by its number: the one a glyph's
    /// text is in, or the one an object was set from.
    fn block(&self, span: Span) -> Option<usize> {
        match span.get() {
            SpanKind::Range { id, range } if id == self.file => Some(range.start),
            _ => {
                let at = self.object_at(span)?.source.start;
                self.blocks.partition_point(|&b| b <= at).checked_sub(1)
            }
        }
    }

    /// A tile as an SVG document, the tile's size, on no ground: the host
    /// draws the paper, and the tile over it.
    #[cfg(feature = "svg")]
    pub fn tile_svg(&self, tile: &crate::tiles::Tile) -> String {
        use typst::foundations::Smart;
        use typst::layout::{Abs, Sides};
        let Some(page) = self.document.pages().get(tile.page) else {
            return String::new();
        };
        let mut page = page.clone();
        page.frame = tile.frame.clone();
        page.fill = Smart::Custom(None);
        page.bleed = Sides::splat(Abs::zero());
        typst_svg::svg(&page, &typst_svg::SvgOptions::default())
    }

    /// Each page's size and glyphs.
    pub fn pages(&self) -> Vec<Page> {
        self.document
            .pages()
            .iter()
            .map(|page| {
                let mut glyphs = Vec::new();
                self.glyphs(&page.frame, Transform::identity(), &mut glyphs);
                Page {
                    width: page.frame.width().to_pt(),
                    height: page.frame.height().to_pt(),
                    glyphs,
                }
            })
            .collect()
    }

    fn glyphs(&self, frame: &Frame, ts: Transform, out: &mut Vec<Glyph>) {
        for (pos, item) in frame.items() {
            match item {
                FrameItem::Group(group) => {
                    let ts = ts
                        .pre_concat(Transform::translate(pos.x, pos.y))
                        .pre_concat(group.transform);
                    self.glyphs(&group.frame, ts, out);
                }
                FrameItem::Text(text) => {
                    let size = text.size;
                    let metrics = text.font.metrics();
                    let scale = ts.sy.get().abs();
                    let mut cursor = pos.x;
                    for g in &text.glyphs {
                        let at =
                            Point::new(cursor + g.x_offset.at(size), pos.y - g.y_offset.at(size))
                                .transform(ts);
                        let width = g.x_advance.at(size).to_pt() * ts.sx.get();
                        cursor += g.x_advance.at(size);
                        let drawn = &text.text[g.range()];
                        out.push(Glyph {
                            x: at.x.to_pt(),
                            baseline: at.y.to_pt(),
                            width,
                            ascent: metrics.ascender.at(size).to_pt() * scale,
                            descent: -metrics.descender.at(size).to_pt() * scale,
                            text: drawn.to_string(),
                            source: self.source(g.span, drawn.len()),
                        });
                    }
                }
                FrameItem::Image(_, size, span) => {
                    self.object(*span, Point::new(pos.x, pos.y), *size, ts, out);
                }
                FrameItem::Shape(shape, span) => {
                    if let typst::visualize::Geometry::Rect(size) = shape.geometry {
                        self.object(*span, Point::new(pos.x, pos.y), size, ts, out);
                    }
                }
                _ => {}
            }
        }
    }

    /// The glyph of the object drawn by the element `span` names, at `pos`,
    /// `size` big, under `ts`, if it is one.
    fn object(
        &self,
        span: Span,
        pos: Point,
        size: typst::layout::Size,
        ts: Transform,
        out: &mut Vec<Glyph>,
    ) {
        let Some(object) = self.object_at(span) else {
            return;
        };
        let at = pos.transform(ts);
        let width = size.x.to_pt() * ts.sx.get().abs();
        let height = size.y.to_pt() * ts.sy.get().abs();
        let descent = height * object.depth;
        out.push(Glyph {
            x: at.x.to_pt(),
            baseline: at.y.to_pt() + height - descent,
            width,
            ascent: height - descent,
            descent,
            text: OBJECT.to_owned(),
            source: Some(object.source.clone()),
        });
    }

    /// The object drawn by the element `span` names, if it is one.
    fn object_at(&self, span: Span) -> Option<&crate::Object> {
        if self.objects.is_empty() || span.id() != Some(self.main.id()) {
            return None;
        }
        let at = self.main.find(span)?.range().start;
        self.objects
            .get(crate::typst_emit::object_at(self.main.text(), at)?)
    }

    /// The bytes of the source a glyph `len` bytes long came from, from its
    /// span and its offset into the text that span names.
    fn source(&self, (span, offset): (Span, u16), len: usize) -> Option<Range<usize>> {
        match span.get() {
            SpanKind::Range { id, range } if id == self.file => {
                let start = self.blocks.get(range.start)? + range.end + offset as usize;
                Some(start..start + len)
            }
            _ => None,
        }
    }
}

impl Default for Typesetter {
    fn default() -> Self {
        Self::new()
    }
}

/// What a compile set, or why it could not.
fn checked(
    world: &ExportWorld,
    result: Warned<SourceResult<PagedDocument>>,
) -> Result<PagedDocument> {
    match result.output {
        Ok(doc) => Ok(doc),
        Err(errors) => {
            // Typst diagnostics point into generated source the user never
            // wrote, so quote the offending line as well as the message.
            let mut msg = String::from("typst failed to compile the generated document:\n");
            let mut ours = false;
            for e in errors.iter().take(10) {
                msg.push_str(&format!("  - {}\n", e.message));
                // Quote the offending source. Typst is pointing into markup we
                // generated, not anything the user wrote, so the message alone
                // is rarely enough to act on.
                let Some(id) = e.span.id() else { continue };
                if id == world.main() {
                    ours = true;
                    if let Some(range) = world.range(e.span)
                        && let Some(text) = world.main_text().get(range)
                    {
                        msg.push_str(&format!("    at: {}\n", text.trim()));
                    }
                } else if let typst::syntax::VirtualRoot::Package(spec) = id.root()
                    && let Ok(source) = world.source(id)
                    && let Some(range) = world.range(e.span)
                {
                    // In a package: a template, which twig-export did not write.
                    let line = source
                        .lines()
                        .byte_to_line(range.start)
                        .map_or(0, |l| l + 1);
                    let text = source.text().get(range).unwrap_or_default();
                    msg.push_str(&format!(
                        "    in {spec}/{}:{line}: {}\n",
                        id.vpath().get_without_slash(),
                        text.lines().next().unwrap_or_default().trim()
                    ));
                }
            }
            if ours {
                msg.push_str(
                    "\nThis is a twig-export bug or a bad `raw.typst` escape hatch in your config.\n\
                     Re-run with `-o out.typ` to inspect the generated source.",
                );
            }
            bail!(msg.trim_end().to_owned());
        }
    }
}

#[cfg(feature = "write-pdf")]
fn write(document: &PagedDocument) -> Result<Vec<u8>> {
    typst_pdf::pdf(document, &typst_pdf::PdfOptions::default())
        .map_err(|e| anyhow!("PDF writing failed: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "#set page(width: 200pt, height: 100pt)\n= One\n#pagebreak()\n= Two";

    /// A host's font files come first, ahead of the embedded faces and the
    /// system's, which are all still there after them.
    #[test]
    fn a_hosts_fonts_are_found_first() {
        let (font, _) = typst_kit::fonts::embedded()
            .last()
            .expect("an embedded face");
        let family = font.info().family.clone();
        let plain = Typesetter::new();
        let given = Typesetter::new().with_fonts([font.data().to_vec()]);
        let book = given.fonts.book();
        assert_eq!(
            book.info(0).map(|i| i.family.as_str()),
            Some(family.as_str())
        );
        let count = |b: &typst::text::FontBook| (0..).take_while(|&i| b.info(i).is_some()).count();
        assert_eq!(count(book), count(plain.fonts.book()) + 1);
    }

    #[cfg(feature = "write-pdf")]
    #[test]
    fn a_typesetter_sets_what_compile_in_sets() {
        let ts = Typesetter::new();
        let root = Path::new(".");
        let pdf = ts.pdf(DOC, root).expect("a pdf");
        assert!(pdf.starts_with(b"%PDF"));
        // Again, through the same fonts: the second compile is the first's.
        assert_eq!(ts.pdf(DOC, root).unwrap(), compile_in(DOC, root).unwrap());
    }

    #[cfg(feature = "write-pdf")]
    #[test]
    fn a_typesetter_says_why_it_cannot_set() {
        let err = Typesetter::new()
            .pdf("#nonesuch()", Path::new("."))
            .unwrap_err();
        assert!(err.to_string().contains("nonesuch"), "{err:#}");
    }

    #[cfg(feature = "svg")]
    #[test]
    fn each_page_is_an_svg_the_size_of_the_pdfs() {
        let pages = Typesetter::new().svg(DOC, Path::new(".")).expect("pages");
        assert_eq!(pages.len(), 2);
        for page in &pages {
            assert!(page.starts_with("<svg"), "{}", &page[..40.min(page.len())]);
            assert!(page.contains(r#"viewBox="0 0 200 100""#), "{page}");
        }
    }
}
