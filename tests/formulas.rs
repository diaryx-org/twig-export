//! Formulas set as words (`render_words_with`, `Typesetter::lay_out`): as
//! the host draws them ([`Hooks::formula`]), each an object on its line's
//! baseline, or as their TeX where it draws none.

#![cfg(feature = "pdf")]

use std::path::Path;
use std::sync::Arc;

use twig_export::config::Config;
use twig_export::pdf::{Glyph, Layout, OBJECT, Typesetter};
use twig_export::{Extensions, Formula, Hooks, parse, render_words_with};

/// Draws every formula but `\bad` as a box: 2em wide, 1em up and 0.5em down.
struct Host;

impl Hooks for Host {
    fn formula(&self, _at: usize, tex: &str, display: bool) -> Option<Formula> {
        let width = if display { 100.0 } else { 2.0 };
        (tex.trim() != "\\bad").then(|| Formula {
            svg: Arc::from(
                format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"15\">\
                     <rect width=\"{}\" height=\"15\" fill=\"currentColor\"/></svg>",
                    width * 10.0,
                    width * 10.0
                )
                .as_bytes(),
            ),
            width,
            height: 1.0,
            depth: 0.5,
        })
    }
}

fn set(source: &str, host: &dyn Hooks, preamble: &str) -> Layout {
    let format = twig_markdown::format();
    let ext = Extensions {
        math: true,
        ..Extensions::default()
    };
    let mut cfg = Config::default();
    cfg.document.size = Some("10pt".into());
    cfg.document.raw_preamble = Some(preamble.into());
    let words = render_words_with(parse(source, format, ext).unwrap(), source, &cfg, host).unwrap();
    Typesetter::new()
        .lay_out(&words, Path::new("/nonexistent"))
        .expect("the document sets")
}

fn glyphs(layout: &Layout) -> Vec<Glyph> {
    layout.pages().into_iter().flat_map(|p| p.glyphs).collect()
}

fn at<'a>(all: &'a [Glyph], source: &str, what: &str) -> &'a Glyph {
    let from = source.find(what).unwrap();
    all.iter()
        .find(|g| g.source.as_ref().is_some_and(|r| r.start == from))
        .unwrap_or_else(|| panic!("{what:?} is set"))
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

/// In its line: on its baseline, as big as the text there makes it, an
/// object of its bytes, with the text going on after it.
#[test]
fn an_inline_formula_stands_on_its_lines_baseline() {
    let src = "One $x^2$(two).\n\n# Head $y$\n\nA note[^1].\n\n[^1]: With $z$ in it.\n";
    let all = glyphs(&set(src, &Host, ""));
    let (f, one) = (at(&all, src, "$x^2$"), at(&all, src, "One"));
    assert_eq!(f.text, OBJECT);
    let span = src.find("$x^2$").unwrap();
    assert_eq!(f.source, Some(span..span + 5));
    assert!(near(f.baseline, one.baseline), "{f:?} {one:?}");
    assert!(near(f.width, 20.0) && near(f.ascent, 10.0) && near(f.descent, 5.0));
    let after = at(&all, src, "(two)");
    assert!(near(after.x, f.x + f.width), "{after:?} {f:?}");
    assert!(
        at(&all, src, "$y$").width > f.width,
        "a heading's is larger"
    );
    assert!(at(&all, src, "$z$").width < f.width, "a note's is smaller");
}

/// On its own line: centred, and no wider than the column.
#[test]
fn a_display_formula_is_centred_and_fits() {
    let src = "Above.\n\n$$\nx\n$$\n\nBelow.\n";
    let all = glyphs(&set(src, &Host, ""));
    let (f, above) = (at(&all, src, "$$"), at(&all, src, "Above"));
    assert!(near(f.x, above.x), "as wide as the column: {f:?}");
    assert!(f.width < 500.0, "{f:?}");
    assert!(near((f.ascent + f.descent) / f.width, 15.0 / 1000.0));
    assert!(f.baseline > above.baseline);
    assert!(at(&all, src, "Below").baseline > f.baseline + f.descent);
}

/// One the host does not draw is its TeX, set from its bytes.
#[test]
fn a_formula_not_drawn_is_its_tex() {
    let src = "An $\\bad$ one.\n\n$$\n\\bad\n$$\n";
    let layout = set(src, &Host, "");
    let all = glyphs(&layout);
    assert!(all.iter().all(|g| g.text != OBJECT));
    assert_eq!(at(&all, src, "\\bad").text, "\\");
    let tex = all.iter().filter(|g| g.text == "\\").count();
    assert_eq!(tex, 2, "the display one too");
}

/// It is drawn in the colour of the text it is in.
#[cfg(feature = "svg")]
#[test]
fn a_formula_is_inked_as_its_text() {
    use base64::Engine as _;
    let src = "One $x$.\n";
    let drawn = set(src, &Host, "#set text(fill: rgb(\"#12ab34\"))").svg();
    let data = drawn[0]
        .split("data:image/svg+xml;base64,")
        .nth(1)
        .and_then(|d| d.split('"').next())
        .expect("the formula is a picture in the page");
    let svg = base64::engine::general_purpose::STANDARD
        .decode(data)
        .unwrap();
    let svg = String::from_utf8(svg).unwrap();
    assert!(
        svg.contains("#12ab34") && !svg.contains("currentColor"),
        "{svg}"
    );
}
