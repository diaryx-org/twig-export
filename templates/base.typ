// The function every data template is set by (src/data.rs): `spec` is the
// template's file, checked and written as a dictionary; the rest are what
// every twig-export template is given (src/templates.rs), and `facts`, what
// twig-export counted in the document: its words, and its first heading.
//
// In `spec`, a face is a list of names, a colour a colour or the name of one
// of the template's, and text with places in it a list of strings and
// `(key, form)` pairs. A heading's em is the body's size; anywhere else, em
// is the size of the text it is about.

#let _faces = (
  serif: ("Literata", "Noto Serif", "Libertinus Serif"),
  sans-serif: ("Atkinson Hyperlegible Next", "Noto Sans", "DejaVu Sans"),
  monospace: ("IBM Plex Mono", "DejaVu Sans Mono"),
  handwritten: ("Caveat", "Noto Serif"),
)

#let _light = (ink: rgb("#1b1b1b"), quiet: rgb("#6b6862"), rule: rgb("#cfccc6"),
  tint: rgb("#f4f2ee"), paper: white, accent: rgb("#8a4b14"))
#let _dark = (ink: rgb("#e8e6e1"), quiet: rgb("#a09d97"), rule: rgb("#4a4846"),
  tint: rgb("#2a2928"), paper: rgb("#1c1b1a"), accent: rgb("#d9a25f"))

// The words of a piece of content.
#let _plain(c) = {
  if type(c) == str { c }
  else if c == none { "" }
  else if c == [ ] { " " }
  else if c.has("text") { _plain(c.text) }
  else if c.has("children") { c.children.map(_plain).join("") }
  else if c.has("body") { _plain(c.body) }
  else if c.has("child") { _plain(c.child) }
  else { "" }
}

// A frontmatter value as text: a list's items joined, a person's name.
#let _text(v) = {
  if v == none { "" }
  else if type(v) == array { v.map(_text).filter(t => t != "").join(", ", default: "") }
  else if type(v) == dictionary { _text(v.at("name", default: none)) }
  else { str(v) }
}

#let _months = ("January", "February", "March", "April", "May", "June", "July",
  "August", "September", "October", "November", "December")

#let _form(v, form) = {
  if form == "last" {
    let first = if type(v) == array { v.at(0, default: none) } else { v }
    _text(first).split().last(default: "")
  } else if form == "day-first" or form == "month-first" {
    let t = _text(v)
    let found = t.match(regex("^(\d{4})-(\d{2})-(\d{2})"))
    if found == none { return t }
    let (y, m, d) = found.captures.map(int)
    if m < 1 or m > 12 { return t }
    let month = _months.at(m - 1)
    if form == "day-first" [#d #month #y] else [#month #d, #y]
  } else if form == "rounded" {
    let t = _text(v)
    if t.match(regex("^\d{1,15}$")) == none { return t }
    let n = calc.max(calc.round(int(t) / 100) * 100, 100)
    // In threes, as a cover sheet writes a count.
    let digits = str(n)
    if n < 1000 { digits } else { digits.slice(0, -3) + "," + digits.slice(-3) }
  } else if form == "upper" { upper(_text(v)) }
  else { _text(v) }
}

// Text with places in it, or `none` if it has places and none is filled.
// The words before the first place go with the first that is filled, and
// words between two only between two that are.
#let _fill(parts, meta, facts) = {
  let value((key, form)) = {
    if key == "page" { return context counter(page).display("1") }
    if key == "pages" { return context counter(page).final().first() }
    let v = if key == "words" { facts.at("words", default: none) } else { meta.at(key, default: none) }
    if key == "title" and _text(v) == "" { v = facts.at("heading", default: none) }
    let shown = _form(v, form)
    if shown == "" { none } else { shown }
  }
  if parts.all(p => type(p) == str) { return parts.join("") }
  let out = []
  // The words since the last place filled, and whether any and the last is.
  let (between, any, last) = (none, false, false)
  for p in parts {
    if type(p) == str { between = p; continue }
    let v = value(p)
    last = v != none
    if not last { continue }
    out += if any { between } else if type(parts.first()) == str { parts.first() }
    out += v
    any = true
    between = none
  }
  if last { out += between }
  if any { out }
}

#let set-in(
  spec,
  body,
  layout: "paged",
  paper: "a4",
  width: auto,
  height: auto,
  size: 11pt,
  face: auto,
  dark: false,
  meta: (:),
  facts: (:),
) = {
  let reflow = layout == "reflow"
  let get(..path, default: none) = {
    let v = spec
    for k in path.pos() {
      if type(v) != dictionary or k not in v { return default }
      v = v.at(k)
    }
    v
  }

  let colors = if dark { _dark + get("colors", "dark", default: (:)) } else {
    _light + get("colors", "light", default: (:))
  }
  let color(c) = if type(c) == str { colors.at(c) } else { c }
  let faces(names) = names.map(n => _faces.at(n, default: (n,))).flatten()

  let b = get("body", default: (:))
  // On a screen, ragged and unhyphenated, unless the template says
  // otherwise for the screen itself.
  if reflow { b += (justify: false, hyphenate: false) + b.at("screen", default: (:)) }
  let body-faces = faces(if face != auto { (face,) } else { b.at("font", default: ("serif",)) })
  // Paper is set at the template's size, if it has one; a screen, at the
  // reader's.
  if not reflow and "size" in b { size = b.size.abs + b.size.em * size }
  let em(length) = length.abs + length.em * size

  // ── The page ──────────────────────────────────────────────────────────
  let margin = get("page", "margin", default: 1in)
  let page-args = if reflow {
    let side = calc.max(em(get("screen", "side", default: 1.5em)),
      (width - em(get("screen", "measure", default: 34em))) / 2)
    (width: width, height: auto, margin: (x: side,
      top: em(get("screen", "top", default: 2em)),
      bottom: em(get("screen", "bottom", default: 3em))))
  } else if width != auto {
    (width: width, height: height, margin: margin)
  } else {
    (paper: paper, margin: margin)
  }
  let sides = (left: left, center: center, right: right)
  let running(of) = {
    let r = get("page", of)
    if r == none or reflow { return auto }
    let at(side) = align(sides.at(side), _fill(r.at(side, default: ()), meta, facts))
    context if r.at("first-page", default: true) or counter(page).get().first() > 1 {
      grid(columns: (auto, 1fr, auto), at("left"), at("center"), at("right"))
    }
  }
  let numbering = get("page", "numbering")
  set page(
    ..page-args,
    // Reflowed, the page is the view's own ground, which the host draws
    // under it; the ink still follows `dark`.
    fill: if reflow { none } else { colors.paper },
    numbering: if reflow { none } else { numbering },
    number-align: sides.at(get("page", "number-align", default: "center")),
    header: running("header"),
    footer: running("footer"),
  )

  // ── The text ──────────────────────────────────────────────────────────
  set text(font: body-faces, size: size, fill: colors.ink, hyphenate: b.at("hyphenate", default: false))
  // Lines spaced as a word processor counts them: single is 1.15 of the
  // size, from baseline to baseline, and a paragraph's last line is as far
  // from the next.
  let lines = b.at("line-spacing", default: none)
  let leading = if lines != none { (lines * 1.15 - 1) * 1em } else { b.at("leading", default: 0.68em) }
  set text(top-edge: 0.8em, bottom-edge: -0.2em) if lines != none
  let spacing = b.at("spacing", default: if lines != none { leading } else { 1.45em })
  set par(
    justify: b.at("justify", default: false),
    leading: leading,
    spacing: spacing,
    first-line-indent: (amount: b.at("indent", default: 0em), all: b.at("indent-every", default: false)),
    overflow-wrap: "break-word",
  )

  // ── Headings ──────────────────────────────────────────────────────────
  let shared = get("heading", default: (:))
  let opening = if reflow { () } else { get("opening", default: ()) }
  let titled = facts.at("heading", default: none) != none
  let shown(o) = {
    if o.at("untitled-only", default: false) and titled { return none }
    let lines = o.lines.map(l => _fill(l, meta, facts)).filter(l => l != none)
    let others = o.at("right", default: ()).map(l => _fill(l, meta, facts)).filter(l => l != none)
    if lines.len() + others.len() == 0 { return none }
    let stack(lines) = {
      set par(first-line-indent: 0pt, justify: false)
      set par(leading: (o.line-spacing * 1.15 - 1) * 1em) if "line-spacing" in o
      set text(top-edge: 0.8em, bottom-edge: -0.2em) if "line-spacing" in o
      lines.join(linebreak())
    }
    if "above" in o { v(em(o.above)) }
    block(width: 100%, spacing: spacing, {
      set text(
        size: em(o.at("size", default: 1em)),
        weight: o.at("weight", default: "regular"),
        style: if o.at("italic", default: false) { "italic" } else { "normal" },
      )
      if others.len() == 0 { align(sides.at(o.at("align", default: "left")), stack(lines)) } else {
        grid(columns: (1fr, auto), stack(lines), align(right, stack(others)))
      }
    })
    if "below" in o { v(em(o.below)) }
    if o.at("page-break", default: false) { pagebreak(weak: true) }
  }
  // After the title: in its order, where the title is not a heading.
  let after-title = opening.filter(o => titled and o.at("place", default: "start") == "after-title")
  let before = opening.filter(o => o not in after-title)

  let references = get("references")
  let titles = if references == none { () } else { references.titles.map(lower) }
  let listed = state("twig-references", false)
  let is-list(it) = lower(_plain(it.body)).trim() in titles

  let gap = if lines != none { (spacing, spacing) } else { (1.6em, 0.8em) }
  let headed(body, level) = {
    let h = shared + shared.at(str(level), default: (:))
    let which = heading.where(level: level)
    // Sizes are lengths, not em: Typst has em of its own on a heading.
    show which: set text(
      font: if "font" in h { faces(h.font) } else { body-faces },
      size: em(h.at("size", default: 1em)),
      weight: h.at("weight", default: "bold"),
      style: if h.at("italic", default: false) { "italic" } else { "normal" },
      fill: color(h.at("color", default: "ink")),
      tracking: em(h.at("tracking", default: 0em)),
    )
    // A page of its own: the space above is a drop from the page's top,
    // where a block's would be taken up.
    let starts = h.at("new-page", default: false) and not reflow
    let above = em(h.at("above", default: gap.first()))
    show which: set block(
      above: if starts { 0pt } else { above },
      below: em(h.at("below", default: gap.last())),
    )
    show which: set align(sides.at(h.at("align", default: "left")))
    show which: set par(justify: false, first-line-indent: 0pt)
    let drawn = h.at("capitals", default: false) or "underline" in h
    show which: it => {
      if starts {
        pagebreak(weak: true)
        if "above" in h { v(above) }
      } else if not reflow and references != none and references.at("new-page", default: false) and is-list(it) {
        pagebreak(weak: true)
      }
      if titles.len() > 0 { listed.update(is-list(it)) }
      if drawn {
        let words = if h.at("capitals", default: false) { upper(it.body) } else { it.body }
        if "underline" in h {
          block(width: 100%, sticky: true, stroke: (bottom: h.underline + colors.ink),
            inset: (bottom: em(h.at("underline-gap", default: 0.4em))), words)
        } else { block(sticky: true, words) }
      } else { it }
      if level == 1 and after-title.len() > 0 {
        context if query(selector(heading.where(level: 1)).before(here())).len() <= 1 {
          set text(size: size, weight: "regular", style: "normal", fill: colors.ink,
            font: body-faces, tracking: 0pt)
          set align(left)
          after-title.map(shown).join()
        }
      }
    }
    body
  }

  // An entry in a list of references hangs from its first line.
  let hang = if references == none { none } else { references.at("hanging-indent", default: none) }
  show par: it => {
    if hang == none or it.hanging-indent != 0pt { it } else {
      context if listed.get() { par(hanging-indent: hang, first-line-indent: 0pt, it.body) } else { it }
    }
  }

  // ── The other blocks ──────────────────────────────────────────────────
  let code = get("code", default: (:))
  let inset = (x: code.at("pad-x", default: 0.9em), y: code.at("pad-y", default: 0.75em))
  let radius = code.at("radius", default: 2pt)
  show raw: set text(font: _faces.monospace, size: code.at("size", default: 0.88em))
  show raw.where(block: false): it => if code.at("tint-inline", default: false) {
    box(fill: colors.tint, inset: (x: 0.25em), outset: (y: 0.2em), radius: 3pt, it)
  } else { it }
  show raw.where(block: true): it => block(
    width: 100%, fill: colors.tint, inset: inset, radius: radius, it,
  )

  let q = get("quote", default: (:))
  show quote.where(block: true): it => block(
    inset: (left: q.at("left", default: 1.2em), right: q.at("right", default: 0em), y: q.at("pad", default: 0em)),
    stroke: if "bar" in q { (left: q.bar + color(q.at("bar-color", default: "rule"))) },
    text(
      size: q.at("size", default: 1em),
      style: if q.at("italic", default: false) { "italic" } else { "normal" },
      fill: color(q.at("color", default: "ink")),
      it.body,
    ),
  )

  let link-style = get("link", "style", default: "plain")
  show link: it => if link-style == "underline" {
    underline(offset: 2pt, stroke: 0.4pt + colors.accent, it)
  } else if link-style == "color" { text(fill: colors.accent, it) } else { it }

  let l = get("list", default: (:))
  set list(
    marker: text(fill: color(l.at("marker-color", default: "ink")), l.at("marker", default: "•")),
    indent: l.at("indent", default: 0.4em),
  )
  set enum(indent: l.at("indent", default: 0.4em))

  let t = get("table", default: (:))
  let thin = t.at("line-width", default: 0.5pt)
  let ruling = t.at("lines", default: "grid")
  set table(
    stroke: if ruling == "grid" { thin + colors.rule } else if ruling == "rows" {
      (x, y) => if y == 0 { (bottom: t.at("head-width", default: thin) + colors.ink) } else {
        (bottom: thin + colors.rule)
      }
    },
    inset: (x: t.at("pad-x", default: 0.6em), y: t.at("pad-y", default: 0.45em)),
  )

  let f = get("footnote", default: (:))
  set footnote.entry(separator: line(
    length: f.at("line-length", default: 25) * 1%,
    stroke: f.at("line-width", default: 0.5pt) + color(f.at("line-color", default: "rule")),
  ))
  set line(stroke: get("break", "line-width", default: 0.5pt) + colors.rule)
  let scene = get("break", "text")
  // The document's own line is the page's width; a footnote's is less.
  show line.where(length: 100%): it => if scene == none { it } else {
    align(center, block(spacing: spacing, scene))
  }

  before.map(shown).join()
  range(1, 7).fold(body, headed)
}
