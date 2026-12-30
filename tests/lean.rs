//! Every built-in template sets the same pages whether or not the `language`
//! feature is on.
//!
//! Without it, Typst is built without what the templates and the emitter
//! never name, and leaving out too much is not always an error: a page may
//! only come out without its running head, or a list without its text. So the
//! pages are held to what they were set as with it, `tests/golden/pages.txt`,
//! and the test is run in both shapes:
//!
//! ```sh
//! cargo test --test lean --features svg
//! cargo test --test lean --no-default-features --features typeset,svg,highlight
//! ```
//!
//! `UPDATE_GOLDEN=1` with the first writes the file again, where the pages
//! are meant to have changed.
#![cfg(all(feature = "svg", feature = "highlight"))]

use std::fmt::Write;
use std::path::Path;

use twig_export::config::Config;
use twig_export::fonts::{Shelf, catalog, embedded};
use twig_export::pdf::Typesetter;
use twig_export::templates::{BUILTIN, SAMPLE};

const GOLDEN: &str = "tests/golden/pages.txt";

/// What the sample has not got: a task list, a definition list, aligned
/// cells, a TeX formula, scripts of other kinds, every level of heading.
const MORE: &str = "---\ntitle: The Loom\nauthor: Ada Lovelace\ndate: 2026-12-21\n\
course: English 101\n---\n\n# One\n\nA *word*, **bold**, `code`, ~~gone~~, H~2~O, \
[a link](https://example.com) and a note.[^1] \u{2019}Quoted\u{2019} 日本語の文章。 ภาษาไทยภาษาไทย\n\n\
> A quotation\n> > in another\n\n- [ ] a task\n- [x] done\n  1. one\n  2. two\n\n\
| a | b |\n|:-|-:|\n| 1 | 2 |\n\n```rust\nfn main() { println!(\"{}\", 1); }\n```\n\n\
$x^2$ and\n\n$$\\frac{a}{b}$$\n\n---\n\n## Two\n\nterm\n: its meaning\n\n### Works Cited\n\n\
Lovelace, Ada. *Notes*. 1843, a very long entry that runs over the end of its line so \
that it hangs from the first of them.\n\n#### Four\n\n##### Five\n\n###### Six\n\n\
The end.\n\n[^1]: A note at the foot, `with code`.\n";

/// FNV-1a: the same in every build, as std's hasher does not promise to be.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A line for each page of each document in each template, layout and light,
/// with and without a contents page.
fn pages() -> String {
    // The fonts Typst ships with and none of the system's.
    let files = embedded();
    let json = catalog(files.iter().map(|(n, d)| (n.as_str(), d.as_slice())));
    let shelf = Shelf::new(&json).expect("a shelf");
    for (name, data) in files {
        shelf.give(&name, data);
    }
    let ts = Typesetter::shelved(shelf).with_today(Some((2026, 10, 27)));
    let format = twig_markdown::format();
    let ext = twig_export::Extensions::default();
    // Long enough to turn pages.
    let long = format!("{SAMPLE}\n\n{}", "A paragraph of plain words. ".repeat(400));
    let mut out = String::new();
    for template in BUILTIN {
        for (layout, dark) in [
            ("paged", false),
            ("paged", true),
            ("reflow", false),
            ("reflow", true),
        ] {
            for (name, doc) in [("sample", SAMPLE), ("more", MORE), ("long", &long)] {
                for contents in [false, true] {
                    let mut cfg = Config::default();
                    cfg.document.template = Some(template.name.into());
                    cfg.document.layout = Some(layout.into());
                    cfg.document.dark = Some(dark);
                    cfg.document.toc_depth = contents.then_some(3);
                    cfg.document.template_meta = Some(vec!["*".into()]);
                    if layout == "reflow" {
                        cfg.document.page_width = Some("480pt".into());
                    }
                    let tree = twig_export::parse(doc, format, ext).expect("it parses");
                    let words = twig_export::render_words(tree, doc, &cfg).expect("it renders");
                    let at = format!(
                        "{} {layout}{} {name}{}",
                        template.name,
                        if dark { " dark" } else { "" },
                        if contents { " contents" } else { "" }
                    );
                    let set = ts
                        .lay_out(&words, Path::new("."))
                        .unwrap_or_else(|e| panic!("{at}: {e:#}"));
                    for (i, (svg, page)) in set.svg().iter().zip(set.pages()).enumerate() {
                        let glyphs = page.glyphs.len();
                        writeln!(out, "{at} {}: {glyphs} glyphs, {:016x}", i + 1, hash(svg))
                            .unwrap();
                    }
                }
            }
        }
    }
    out
}

#[test]
fn templates_set_the_same_without_the_rest_of_the_language() {
    let pages = pages();
    if cfg!(feature = "language") && std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(GOLDEN, &pages).expect("the golden file is written");
        return;
    }
    let golden = std::fs::read_to_string(GOLDEN).expect("the golden file");
    for (got, want) in pages.lines().zip(golden.lines()) {
        assert_eq!(got, want);
    }
    assert_eq!(pages.lines().count(), golden.lines().count());
}

/// A document rendered in one program is set in another as it is here.
#[test]
fn words_are_data() {
    let src = "![a dot](data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI5IiBoZWlnaHQ9IjkiLz4=)\n\nAnd `code`.\n";
    let format = twig_markdown::format();
    let tree = twig_export::parse(src, format, Default::default()).unwrap();
    let words = twig_export::render_words(tree, src, &Config::default()).unwrap();
    assert_eq!(words.files.len(), 1);
    let sent = serde_json::to_string(&words).unwrap();
    let back: twig_export::Words = serde_json::from_str(&sent).unwrap();
    assert_eq!(back.files, words.files);
    let ts = Typesetter::new();
    let set = |w| ts.lay_out(w, Path::new(".")).unwrap().svg();
    assert_eq!(set(&back), set(&words));
}
