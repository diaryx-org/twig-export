---
title: Twig Export
author: adammharris
created: 2026-08-13T16:28:00-07:00
updated: 2026-08-13T17:40:00-07:00
contents: ['[DESIGN](/DESIGN.md)', '[Proposals](/docs/proposals/proposals.md)', '[Tasks](/docs/tasks/tasks.md)']
---

# Twig Export

Render [Twig](https://github.com/diaryx-org/twig) document ASTs to **Typst**
and **PDF**, with a configurable map from in-text directives and document
metadata to styling.

```sh
twig-export report.md -c style.toml --directives -o report.pdf
twig-export report.md -c style.toml --directives -o report.typ   # inspect the Typst
twig-export report.md -c style.toml --directives --explain       # why didn't my rule fire?
```

## Why a separate project

Twig's charter rules out first-class presentation formats — but its
architecture already anticipates one. `crates/twig/src/format.rs` splits
`Format` (what Twig can *parse*) from `Target` (what Twig can *write*)
precisely so an **export-only** target is expressible, and Twig's
`docs/DESIGN.md` names PDF as the motivating case. This crate is that target, built outside
Twig's tree where the presentation concerns belong. It consumes Twig's
published AST and adds nothing to Twig's parse surface.

## Why Typst rather than handrolling

Writing a PDF container is the easy half. The other half is a typesetting
engine — font subsetting and embedding, shaping, line breaking, hyphenation,
pagination with widow and orphan control, footnote carry-over — and none of it
is document-AST work.

The deciding argument is the config, though. Typst's `set`/`show` rules are
already a selector→styling language, so the style map *compiles to* something
instead of being interpreted by a layout engine that would also have to be
written. Handrolling means inventing the vocabulary **and** implementing every
property in it.

`.typ` is the real target and PDF is a compile step on top. That keeps the
whole interesting surface text-to-text, so it tests with golden files rather
than by diffing binary PDFs — and a `.typ` file is a useful artifact for
anyone who wants to take the result further by hand.

## The config

Written in any language [`fig`](https://github.com/diaryx-org/fig) speaks —
`.toml`, `.yaml`, `.json`, `.figl` — because the same parser reads the
document's frontmatter, whose language is whatever the author's fence tag said.

A rule's `select` is a **Twig selector**, resolved by Twig's own engine. So
anything you can find with `twig query 'container[name=note][class~=warn]'` is
something you can style, with identical semantics and no second grammar to
drift.

```toml
[document]
paper = "a4"
margin = "2.5cm"
page-numbering = "1"

# Frontmatter keys → document settings. A key nothing binds is inert.
[document.from-metadata]
title = "title"
paper = "pdf-paper"

[[rule]]
select = "heading[level=1]"
size = "20pt"
weight = "bold"

[[rule]]
select = "container[name=note]"

[rule.box]
fill = "#eef2ff"
stroke = "#8899cc"
padding = "0.8em"
radius = "3pt"

# Only the fill is restated; stroke, padding and radius are inherited.
[[rule]]
select = "container[name=note][class~=warn]"

[rule.box]
fill = "#fff0f0"

# Audience filtering: drop a directive and its whole subtree.
[[rule]]
select = "container[name=internal]"
hidden = true
```

Rules apply in **source order**, each overlaying the last property by
property. There is deliberately no CSS-style specificity — put the general
rule first and the specific one after.

### Config diagnostics

The config is validated by [`fig-schema`](https://crates.io/crates/fig-schema)
against the value tree *before* deserialization, so every problem is reported
with its path and a near-miss suggestion, and all of them at once:

```
twig-export: in config style.toml: invalid config:
  rule[0].weigth: “weigth” is not a known value — did you mean “weight”?
  rule[1].weight: “semibol” is not a known value — did you mean “semibold”?
  rule[1].box.padding: “3” has no unit — expected a number followed by pt, mm, cm, in, em, %, fr
  rule[1].box.fill: “#xyz” is not a #rgb / #rrggbb / #rrggbbaa colour
```

Vocabularies are closed where the set really is fixed (`weight`, `align`,
`break-before`) and open where it is not (`paper`, `font`). A closed one
rejects; an open one warns and passes the value through to Typst:

```
twig-export: warning: document.paper: “a9” is not a known value
```

The style vocabulary is **backend-neutral** (`font`, `size`, `weight`,
`leading`, `space-before`, `align`, `break-before`, `box`, `hidden`, `unwrap`,
…), so a future CSS-paged-media backend could honour the same file. Anything
it cannot express goes through a `[rule.raw]` block that names Typst
explicitly, so reading a config makes obvious which parts are portable.

## Templates

`document.template` names a kind of page, which sets the page, the text and
every element. twig-export has six: `classic`, `modern`, `editorial`, `mla`,
`apa` and `manuscript`. Each is a file of settings with no Typst in it, in any
language fig reads ([`templates/`](templates)), and so is one of your own:

```toml
label = "Lab Report"

[page]
margin = "1in"
header = { left = "{course}", right = "{author.last} {page}", first-page = false }

[body]
font = ["Times New Roman", "serif"]   # looked for in order; serif is a face by word
size = "12pt"                         # on paper; on a screen, the reader's own
line-spacing = 2
indent = "0.5in"

[heading.1]
align = "center"

[references]
titles = ["References"]
hanging-indent = "0.5in"

[[opening]]                           # what stands before the document's text, on paper
lines = ["{author}", "{course}", "{date.day-first}"]

[[field]]                             # what an editor asks the writer for
key = "course"
label = "Course"
```

`{course}` is the frontmatter's; `{page}`, `{pages}`, `{words}` and `{title}`
(the frontmatter's, or the first heading) are the document's. A form follows a
dot: `last` (a last name), `day-first` and `month-first` (a date), `rounded`,
`upper`. What a document does not say is left out, with the words around it.
Every key is in [`src/data.rs`](src/data.rs), and a mistake is named where it
is, with what was likely meant.

Saved as `lab.toml` in a folder given with `--templates`, it is
`template = "@data/lab:0.1.0"`; `--check @data/lab:0.1.0` sets a sample in it.
No text in the file can become code, so a host sets a document in one without
the care it takes over a template written in Typst.

A Typst package is a template too, named by its spec, and a Typst Universe
template is made one by `--install` and `--adapt` (`src/adapt.rs`).

## The document's half

The config decides what a document is *allowed* to say about itself. A
document carrying `pdf-paper: a3` changes nothing unless the config bound it,
and a directive no rule mentions does nothing. The config is the authority and
the document is the input — which is what makes it safe to render someone
else's document.

## Building

```sh
cargo build                          # with the in-process Typst compiler
cargo build --no-default-features    # Typst emission only; no PDF, builds fast
cargo build --features html          # + experimental HTML export
cargo test
cargo doc --no-deps --document-private-items --all-features    # fails on a broken doc link
```

The `pdf` feature links the Typst compiler in-process, so a single binary
produces PDF with no external toolchain. Without it the crate still emits
`.typ`, which is where all the logic worth testing lives.

A program that downloads its code takes less of it: `typeset` lays documents
out in the built-in templates and data templates, `write-pdf` writes them, and
`language` is the rest of Typst a template of someone else's may name (math,
the data loaders, symbols, CMYK's profile, Unicode in a `regex`). `highlight`
highlights code; without it a shelf is handed a function to,
`Shelf::highlight_by`, of a module fetched when it is first wanted, say. `pdf`
is all four. `typeset` alone reads an image no further than its size, and
leaves decoding it to what draws the SVG it is in; `write-pdf` brings that too.
`tests/lean.rs` holds the built-in templates to setting the same pages, glyph
for glyph, with `language` and without.

The `html` feature does the same through Typst's own HTML backend
(`-o out.html`), but is opt-in rather than default: Typst calls that backend
"under active development and incomplete," and it silently drops the
*content* (not just the styling) of a couple of PDF-oriented constructs — see
`src/html.rs` for what `typst_emit.rs` already works around and what to check
before trusting a new one.

## Status

Covered: headings, paragraphs, emphasis/strong/code, links, images, block
quotes, code blocks with language, bullet/ordered/task/definition lists,
tables with alignment and spans, line blocks, footnotes, thematic breaks,
containers and directives, metadata islands, smart punctuation. Formulas
(`--math`) are drawn by a host that draws them (`Hooks::formula`), and set as
their TeX, as code, without one, as by the command.

Not yet: citations, and per-page furniture beyond a page-number pattern.

## License

Licensed under either of Apache License 2.0 or MIT license at your option.
