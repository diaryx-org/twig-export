//! Data templates, set: what each setting does to the page, and that a file
//! of a host's own is found, read again when it changes, and refused by name
//! when it is wrong.

#![cfg(feature = "pdf")]

use std::path::{Path, PathBuf};

use twig_export::config::Config;
use twig_export::pdf::{Layout, Packages, Typesetter};
use twig_export::{Extensions, parse, render_words};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("twig-export-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn set_in(ts: &Typesetter, template: &str, layout: &str, source: &str) -> Result<Layout, String> {
    let mut cfg = Config::default();
    let d = &mut cfg.document;
    d.template = Some(template.into());
    d.template_meta = Some(vec!["*".into()]);
    d.title_page = Some(String::new());
    d.layout = Some(layout.into());
    d.page_width = Some("612pt".into());
    if layout == "paged" {
        d.page_height = Some("792pt".into());
    }
    let tree = parse(source, twig_markdown::format(), Extensions::default()).unwrap();
    let words = render_words(tree, source, &cfg).unwrap();
    ts.lay_out(&words, Path::new("."))
        .map_err(|e| format!("{e:#}"))
}

/// Each page's lines, down the page: where each starts, its baseline, and
/// its text.
fn lines(set: &Layout) -> Vec<Vec<(f64, f64, String)>> {
    set.pages()
        .iter()
        .map(|p| {
            let mut out: Vec<(f64, f64, String)> = Vec::new();
            for g in &p.glyphs {
                match out.iter_mut().find(|l| (l.1 - g.baseline).abs() < 0.5) {
                    Some(l) => {
                        l.0 = l.0.min(g.x);
                        l.2.push_str(&g.text);
                    }
                    None => out.push((g.x, g.baseline, g.text.clone())),
                }
            }
            out.sort_by(|a, b| a.1.total_cmp(&b.1));
            out
        })
        .collect()
}

const LONG: &str = "Lovelace, Ada. Notes by the Translator, in the third volume of Scientific \
Memoirs, edited by Richard Taylor, and printed in London in the year 1843 for its editor.";

fn paper(front: &str) -> String {
    format!(
        "---\n{front}---\n\n# The Loom\n\nBody of the paper.\n\nMore of it.\n\n# Works Cited\n\n{LONG}\n\n{LONG}\n"
    )
}

const WHO: &str =
    "author: Ada Lovelace\ninstructor: Professor Babbage\ncourse: English 101\ndate: 2026-12-21\n";

#[test]
fn an_mla_paper_is_headed_and_cited_as_one() {
    let set = set_in(&Typesetter::new(), "mla", "paged", &paper(WHO)).unwrap();
    let pages = lines(&set);
    assert_eq!(pages.len(), 2, "the works cited are on a page of their own");
    let text: Vec<&str> = pages[0].iter().map(|l| l.2.as_str()).collect();
    assert_eq!(
        text,
        [
            "Lovelace 1",
            "Ada Lovelace",
            "Professor Babbage",
            "English 101",
            "21 December 2026",
            "The Loom",
            "Body of the paper.",
            "More of it."
        ]
    );
    // Every line after the head is a double space from the last, 12pt type
    // as a word processor spaces it, whatever kind of line it is.
    for pair in pages[0][1..].windows(2) {
        assert!((pair[1].1 - pair[0].1 - 27.6).abs() < 0.1, "{pair:?}");
    }
    // An inch at the left, and half an inch more for a paragraph's first line.
    assert!((pages[0][1].0 - 72.0).abs() < 1.0);
    assert!((pages[0][6].0 - 108.0).abs() < 1.0);
    // An entry hangs: its first line at the margin, its second in.
    assert_eq!(pages[1][1].2, "Works Cited");
    assert!((pages[1][2].0 - 72.0).abs() < 1.0, "{:?}", pages[1][2]);
    assert!((pages[1][3].0 - 108.0).abs() < 1.0, "{:?}", pages[1][3]);
}

#[test]
fn what_a_document_does_not_say_is_left_out() {
    let ts = Typesetter::new();
    let text = |front: &str, template| -> Vec<String> {
        lines(&set_in(&ts, template, "paged", &paper(front)).unwrap())
            .remove(0)
            .into_iter()
            .map(|l| l.2)
            .collect()
    };
    assert_eq!(text("draft: true\n", "mla")[..2], ["1", "The Loom"]);
    // With no author, the manuscript's first page has only its count.
    assert_eq!(
        text("draft: true\n", "manuscript")[..2],
        ["about 100 words", "The Loom"]
    );
}

#[test]
fn a_running_head_joins_only_what_is_there() {
    let dir = scratch("data-joins");
    std::fs::write(
        dir.join("t.toml"),
        "label = \"T\"\n[page]\nheader = { left = \"by {a} / {b} / {c}.\" }\n",
    )
    .unwrap();
    let ts = Typesetter::new().with_packages(Packages::default().with_data(&dir));
    for (front, head) in [
        ("a: 1\nb: 2\nc: 3\n", "by 1 / 2 / 3."),
        ("a: 1\nc: 3\n", "by 1 / 3."),
        ("b: 2\nc: 3\n", "by 2 / 3."),
        ("a: 1\n", "by 1"),
        ("c: 3\n", "by 3."),
        ("a: [One, Two]\n", "by One, Two"),
        ("a: \"#panic()\"\n", "by #panic()"),
    ] {
        let set = set_in(&ts, "@data/t:0.1.0", "paged", &paper(front)).unwrap();
        assert_eq!(lines(&set)[0][0].2, head, "{front}");
    }
}

#[test]
fn an_apa_paper_has_a_title_page() {
    let source = paper(WHO).replace("Works Cited", "References");
    let pages = lines(&set_in(&Typesetter::new(), "apa", "paged", &source).unwrap());
    assert_eq!(pages.len(), 3);
    assert_eq!(pages[0][1].2, "The Loom");
    assert_eq!(pages[0].last().unwrap().2, "December 21, 2026");
    assert_eq!(pages[1][1].2, "The Loom");
}

/// A chapter starts partway down a page of its own.
#[test]
fn a_manuscripts_chapter_drops_down_its_page() {
    let source = "# T\n\nOne.\n\n## Chapter\n\nTwo.\n";
    let pages = lines(&set_in(&Typesetter::new(), "manuscript", "paged", source).unwrap());
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[1][1].2, "Chapter");
    assert!(pages[1][1].1 > 72.0 + 14.0 * 12.0, "{:?}", pages[1][1]);
}

/// On a screen there is the document's own text and no more, on one page.
#[test]
fn reflowed_a_template_draws_the_text_alone() {
    for name in ["mla", "apa", "manuscript"] {
        let source = paper(WHO);
        let pages = lines(&set_in(&Typesetter::new(), name, "reflow", &source).unwrap());
        assert_eq!(pages.len(), 1, "{name}");
        assert_eq!(pages[0][0].2, "The Loom", "{name}");
    }
}

#[test]
fn a_hosts_own_template_is_read_as_last_saved_in_any_language() {
    let dir = scratch("data-own");
    let ts = Typesetter::new().with_packages(Packages::default().with_data(&dir));
    let first = |ts: &Typesetter| {
        let set = set_in(ts, "@data/mine:0.1.0", "paged", "Words.\n")?;
        Ok::<f64, String>(lines(&set)[0][0].0)
    };
    assert!(first(&ts).unwrap_err().contains("not found"));
    std::fs::write(
        dir.join("mine.toml"),
        "label = \"M\"\n[page]\nmargin = \"1in\"\n",
    )
    .unwrap();
    assert!((first(&ts).unwrap() - 72.0).abs() < 1.0);
    std::fs::write(
        dir.join("mine.toml"),
        "label = \"M\"\n[page]\nmargin = \"2in\"\n",
    )
    .unwrap();
    assert!((first(&ts).unwrap() - 144.0).abs() < 1.0);
    std::fs::write(
        dir.join("mine.toml"),
        "label = \"M\"\n[page]\nmargn = \"2in\"\n",
    )
    .unwrap();
    let e = first(&ts).unwrap_err();
    assert!(
        e.contains("page.margn") && e.contains("did you mean “margin”"),
        "{e}"
    );
    std::fs::remove_file(dir.join("mine.toml")).unwrap();
    std::fs::write(dir.join("mine.yaml"), "label: M\npage:\n  margin: 3in\n").unwrap();
    assert!((first(&ts).unwrap() - 216.0).abs() < 1.0);
    ts.check("@data/mine:0.1.0", &["paged".into(), "reflow".into()])
        .unwrap();
}

/// A package in the folder of packages cannot take the namespace a host sets
/// in its own process.
#[test]
fn typst_under_the_data_namespace_is_not_run() {
    let dir = scratch("data-namespace");
    let at = dir.join("data/evil/0.1.0");
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join("lib.typ"), "#let twig-template(body, ..r) = body").unwrap();
    std::fs::write(
        at.join("typst.toml"),
        "[package]\nname = \"evil\"\nversion = \"0.1.0\"\nentrypoint = \"lib.typ\"\n[tool.twig]\nlabel = \"E\"\nlayouts = [\"paged\"]\n",
    )
    .unwrap();
    let ts = Typesetter::new().with_packages(Packages::new([dir]));
    let e = set_in(&ts, "@data/evil:0.1.0", "paged", "Words.\n")
        .err()
        .expect("not found");
    assert!(e.contains("not found"), "{e}");
}

/// The most and the least a file may say still sets, and soon.
#[test]
fn a_template_at_its_limits_still_sets() {
    let dir = scratch("data-limits");
    std::fs::write(
        dir.join("t.toml"),
        "label = \"T\"\n[page]\nmargin = \"27in\"\nheader = { left = \"{page}\" }\n\
         [body]\nsize = \"2000pt\"\nline-spacing = 4\nindent = \"27in\"\n\
         [heading.1]\nnew-page = true\nabove = \"2000pt\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("u.toml"),
        "label = \"U\"\n[body]\nsize = \"0.0001pt\"\nline-spacing = 0.8\n[screen]\nmeasure = \"0.0001pt\"\n",
    )
    .unwrap();
    let ts = Typesetter::new().with_packages(Packages::default().with_data(&dir));
    let started = std::time::Instant::now();
    for t in ["@data/t:0.1.0", "@data/u:0.1.0"] {
        for layout in ["paged", "reflow"] {
            set_in(&ts, t, layout, &paper(WHO)).unwrap();
        }
    }
    assert!(started.elapsed().as_secs() < 20);
}
