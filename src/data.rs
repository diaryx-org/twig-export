//! Data templates: a kind of page described by a file of settings, with no
//! Typst in it, that a person writes in a form or a text editor.
//!
//! ```toml
//! label = "MLA Paper"
//!
//! [page]
//! margin = "1in"
//!
//! [page.header]
//! right = "{author.last} {page}"
//!
//! [body]
//! font = "Times New Roman"
//! line-spacing = 2
//! indent = "0.5in"
//! ```
//!
//! One Typst function, `templates/base.typ`, sets every data template; the
//! file is its argument. The three templates twig-export has always shipped
//! are data too, so any of them is something to copy and change.
//!
//! ── Why the file cannot run code ───────────────────────────────────────────
//! [`SHAPE`] says what every key is, and is both the check and the
//! translation: a value becomes Typst only as the literal its shape makes of
//! it. A length is a number written again from the number read, a colour is
//! `rgb("…")`, a word is one of a few, and any other text is a quoted
//! string. A key the shape does not have is an error. So a data template
//! can neither loop nor read a file, and a host sets it in its own process
//! ([`crate::templates::is_data`]), where a template that is Typst is
//! someone else's code.
//!
//! ── Text with places in it ─────────────────────────────────────────────────
//! A header, a footer and an opening's lines are text with `{places}`: a
//! frontmatter key, `{instructor}`; `{page}`, `{pages}`, `{words}` and
//! `{title}` (the frontmatter's, or the document's first heading); each with
//! a form after a dot, `{author.last}` ([`FORMS`]). What a document does not
//! say is left out, with the words that joined it to what is there.

use std::fmt::Write as _;

use anyhow::{Context, Result, bail};
use fig_schema::{Term, validate_enum};
use serde::Deserialize;
use serde_json::Value;

/// The namespace a host's data templates are served under: the file
/// `essay.toml` is `@data/essay:0.1.0`.
pub const NAMESPACE: &str = "data";

/// The extensions a data template's file may have, each a language fig
/// reads.
pub const EXTENSIONS: &[&str] = &["toml", "figl", "fig", "yaml", "yml", "json"];

/// The function every data template is set by.
const BASE: &str = include_str!("../templates/base.typ");

/// The forms a place's value can be asked for in: a person's last name, a
/// date as `21 December 2026` or `December 21, 2026`, a count to the nearest
/// hundred, capitals.
pub const FORMS: &[&str] = &["last", "day-first", "month-first", "rounded", "upper"];

/// A data template, read and checked.
#[derive(Clone, Debug)]
pub struct Template {
    /// The name a menu shows.
    pub label: String,
    pub description: Option<String>,
    /// What it asks of a document's frontmatter.
    pub fields: Vec<Field>,
    /// Its settings, as a Typst dictionary.
    spec: String,
}

/// One thing a template asks of a document: a frontmatter key, and how to
/// ask for it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Field {
    pub key: String,
    /// What a form calls it.
    pub label: String,
    #[serde(default)]
    pub example: Option<String>,
}

impl Template {
    /// The template `text` describes, in the fig language `lang` names
    /// (`toml`). An error names every key that is wrong, and where.
    pub fn parse(text: &str, lang: &str) -> Result<Template> {
        #[derive(Deserialize)]
        struct Head {
            label: String,
            #[serde(default)]
            description: Option<String>,
            #[serde(default, rename = "field")]
            fields: Vec<Field>,
        }
        let format = crate::meta::fig_format(lang)
            .with_context(|| format!("{lang:?} is not a language a template can be in"))?;
        let value: Value = fig::from_slice(text.as_bytes(), format)
            .map_err(|e| anyhow::anyhow!("{e}"))
            .context("the template does not parse")?;
        let mut wrong = Vec::new();
        let spec = SHAPE.typst(&value, "", &mut wrong);
        if !wrong.is_empty() {
            bail!("the template has mistakes in it:\n  {}", wrong.join("\n  "));
        }
        let head: Head = serde_json::from_value(value)?;
        Ok(Template {
            label: head.label,
            description: head.description,
            fields: head.fields,
            spec,
        })
    }

    /// Its `typst.toml`, as the package `namespace/name`.
    pub fn manifest(&self, name: &str) -> String {
        // A string quoted as JSON is quoted as TOML.
        let q = |s: &str| Value::from(s).to_string();
        let mut out = format!(
            "[package]\nname = {}\nversion = {}\nentrypoint = \"lib.typ\"\n",
            q(name),
            q(crate::templates::VERSION),
        );
        if let Some(d) = &self.description {
            let _ = writeln!(out, "description = {}", q(d));
        }
        let _ = write!(
            out,
            "\n[tool.twig]\nlabel = {}\nlayouts = [\"paged\", \"reflow\"]\n",
            q(&self.label)
        );
        out
    }

    /// Its `lib.typ`: the function that sets every data template, given
    /// this one's settings. A Typst package of its own, with
    /// [`Self::manifest`].
    pub fn source(&self) -> String {
        format!("{BASE}\n#let twig-template = set-in.with({})\n", self.spec)
    }
}

/// What a value may be, and so what Typst it becomes.
enum Shape {
    /// The keys it may have, each with its shape. `true` for one it must.
    Map(&'static [(&'static str, bool, Shape)]),
    List(&'static Shape),
    /// Either of the two: the second where the value is a map.
    Or(&'static Shape, &'static Shape),
    /// Any text.
    Text,
    /// Text with places in it.
    Places,
    /// One of a few words.
    Word(&'static [&'static str]),
    Bool,
    /// A number, from the first to the second.
    Number(f64, f64),
    /// A length: a number and `pt`, `mm`, `cm`, `in` or `em`.
    Length,
    /// A length above nothing.
    Size,
    /// A colour, `#rrggbb`.
    Hex,
    /// A colour, or the name of one of the template's.
    Color,
    /// A face, or several in the order they are looked for.
    Faces,
}

use Shape::{Bool, Color, Faces, Hex, Length, List, Map, Number, Or, Places, Size, Text, Word};

/// The colours a template names, for its other settings to use.
const COLORS: &[&str] = &["ink", "quiet", "rule", "tint", "paper", "accent"];
const PALETTE: Shape = Map(&[
    ("ink", false, Hex),
    ("quiet", false, Hex),
    ("rule", false, Hex),
    ("tint", false, Hex),
    ("paper", false, Hex),
    ("accent", false, Hex),
]);
const WEIGHTS: Shape = Word(&[
    "thin", "light", "regular", "medium", "semibold", "bold", "black",
]);
const SIDES: Shape = Word(&["left", "center", "right"]);
const MARGINS: Shape = Map(&[
    ("x", false, Length),
    ("y", false, Length),
    ("top", false, Length),
    ("bottom", false, Length),
    ("left", false, Length),
    ("right", false, Length),
    ("inside", false, Length),
    ("outside", false, Length),
]);
/// What runs along the top or the foot of every page.
const RUNNING: Shape = Map(&[
    ("left", false, Places),
    ("center", false, Places),
    ("right", false, Places),
    ("first-page", false, Bool),
]);
const HEADING: Shape = Map(&[
    ("font", false, Faces),
    ("size", false, Size),
    ("weight", false, WEIGHTS),
    ("italic", false, Bool),
    ("align", false, SIDES),
    ("color", false, Color),
    ("capitals", false, Bool),
    ("tracking", false, Length),
    ("above", false, Length),
    ("below", false, Length),
    ("underline", false, Length),
    ("underline-gap", false, Length),
    ("new-page", false, Bool),
]);
macro_rules! body {
    ($($more:tt)*) => {
        Map(&[
            ("font", false, Faces),
            ("size", false, Size),
            ("justify", false, Bool),
            ("hyphenate", false, Bool),
            ("line-spacing", false, Number(0.8, 4.0)),
            ("leading", false, Length),
            ("spacing", false, Length),
            ("indent", false, Length),
            ("indent-every", false, Bool),
            $($more)*
        ])
    };
}
const ON_SCREEN: Shape = body!();

/// Everything a data template can say.
const SHAPE: Shape = Map(&[
    ("label", true, Text),
    ("description", false, Text),
    (
        "page",
        false,
        Map(&[
            ("margin", false, Or(&Length, &MARGINS)),
            ("numbering", false, Text),
            ("number-align", false, SIDES),
            ("header", false, RUNNING),
            ("footer", false, RUNNING),
        ]),
    ),
    (
        "screen",
        false,
        Map(&[
            ("measure", false, Size),
            ("side", false, Length),
            ("top", false, Length),
            ("bottom", false, Length),
        ]),
    ),
    (
        "colors",
        false,
        Map(&[("light", false, PALETTE), ("dark", false, PALETTE)]),
    ),
    ("body", false, body!(("screen", false, ON_SCREEN))),
    (
        "heading",
        false,
        Map(&[
            ("font", false, Faces),
            ("size", false, Size),
            ("weight", false, WEIGHTS),
            ("italic", false, Bool),
            ("align", false, SIDES),
            ("color", false, Color),
            ("above", false, Length),
            ("below", false, Length),
            ("1", false, HEADING),
            ("2", false, HEADING),
            ("3", false, HEADING),
            ("4", false, HEADING),
            ("5", false, HEADING),
            ("6", false, HEADING),
        ]),
    ),
    (
        "quote",
        false,
        Map(&[
            ("size", false, Size),
            ("italic", false, Bool),
            ("color", false, Color),
            ("left", false, Length),
            ("right", false, Length),
            ("pad", false, Length),
            ("bar", false, Length),
            ("bar-color", false, Color),
        ]),
    ),
    (
        "code",
        false,
        Map(&[
            ("size", false, Size),
            ("tint-inline", false, Bool),
            ("pad-x", false, Length),
            ("pad-y", false, Length),
            ("radius", false, Length),
        ]),
    ),
    (
        "link",
        false,
        Map(&[("style", false, Word(&["underline", "color", "plain"]))]),
    ),
    (
        "list",
        false,
        Map(&[
            ("marker", false, Text),
            ("marker-color", false, Color),
            ("indent", false, Length),
        ]),
    ),
    (
        "table",
        false,
        Map(&[
            ("lines", false, Word(&["grid", "rows", "none"])),
            ("line-width", false, Length),
            ("head-width", false, Length),
            ("pad-x", false, Length),
            ("pad-y", false, Length),
        ]),
    ),
    // A line across the page, `---`: how thick, or the text in its place.
    (
        "break",
        false,
        Map(&[("line-width", false, Length), ("text", false, Text)]),
    ),
    (
        "footnote",
        false,
        Map(&[
            ("line-length", false, Number(0.0, 100.0)),
            ("line-width", false, Length),
            ("line-color", false, Color),
        ]),
    ),
    (
        "references",
        false,
        Map(&[
            ("titles", true, List(&Text)),
            ("hanging-indent", false, Length),
            ("new-page", false, Bool),
        ]),
    ),
    (
        "opening",
        false,
        List(&Map(&[
            ("lines", true, List(&Places)),
            ("right", false, List(&Places)),
            ("align", false, SIDES),
            ("weight", false, WEIGHTS),
            ("italic", false, Bool),
            ("size", false, Size),
            ("line-spacing", false, Number(0.8, 4.0)),
            ("above", false, Length),
            ("below", false, Length),
            ("place", false, Word(&["start", "after-title"])),
            ("untitled-only", false, Bool),
            ("page-break", false, Bool),
        ])),
    ),
    (
        "field",
        false,
        List(&Map(&[
            ("key", true, Text),
            ("label", true, Text),
            ("example", false, Text),
        ])),
    ),
]);

impl Shape {
    /// `value`, at `path`, as Typst; what is wrong with it is added to
    /// `wrong`, and the Typst is then of no use.
    fn typst(&self, value: &Value, path: &str, wrong: &mut Vec<String>) -> String {
        match self.literal(value, path, wrong) {
            Ok(typst) => typst,
            Err(why) => {
                let at = if path.is_empty() { "the file" } else { path };
                wrong.push(format!("{at}: {why}"));
                String::new()
            }
        }
    }

    fn literal(
        &self,
        value: &Value,
        path: &str,
        wrong: &mut Vec<String>,
    ) -> Result<String, String> {
        let text = || value.as_str().ok_or("expected text in quotes".to_owned());
        Ok(match self {
            Map(keys) => {
                let map = value
                    .as_object()
                    .ok_or("expected a table of settings".to_owned())?;
                let at = |k: &str| {
                    if path.is_empty() {
                        k.to_owned()
                    } else {
                        format!("{path}.{k}")
                    }
                };
                for (key, required, _) in *keys {
                    if *required && !map.contains_key(*key) {
                        wrong.push(format!("{}: is missing", at(key)));
                    }
                }
                let mut out = String::from("(");
                for (k, v) in map {
                    match keys.iter().find(|(key, ..)| key == k) {
                        Some((_, _, shape)) => {
                            let v = shape.typst(v, &at(k), wrong);
                            let _ = write!(out, "{}: {v}, ", quote(k));
                        }
                        None => {
                            let names: Vec<&str> = keys.iter().map(|(k, ..)| *k).collect();
                            wrong.push(format!("{}: {}", at(k), unknown(k, &names)));
                        }
                    }
                }
                if map.is_empty() {
                    "(:)".into()
                } else {
                    out + ")"
                }
            }
            List(shape) => {
                let items = value.as_array().ok_or("expected a list".to_owned())?;
                let mut out = String::from("(");
                for (i, item) in items.iter().enumerate() {
                    let item = shape.typst(item, &format!("{path}[{i}]"), wrong);
                    let _ = write!(out, "{item}, ");
                }
                out + ")"
            }
            Or(_, map) if value.is_object() => map.literal(value, path, wrong)?,
            Or(other, _) => other.literal(value, path, wrong)?,
            Text => quote(text()?),
            Places => places(text()?)?,
            Word(words) => {
                let word = text()?;
                if !words.contains(&word) {
                    return Err(unknown(word, words));
                }
                quote(word)
            }
            Bool => value
                .as_bool()
                .ok_or("expected true or false".to_owned())?
                .to_string(),
            Number(least, most) => {
                let n = value.as_f64().ok_or("expected a number".to_owned())?;
                if !(*least..=*most).contains(&n) {
                    return Err(format!("{n} is not from {least} to {most}"));
                }
                n.to_string()
            }
            Length => length(text()?)?.1,
            Size => {
                let (n, length) = length(text()?)?;
                if n <= 0.0 {
                    return Err(format!("“{length}” is no size"));
                }
                length
            }
            Hex => hex(text()?)?,
            Color => {
                let color = text()?;
                if COLORS.contains(&color) {
                    quote(color)
                } else if color.starts_with('#') {
                    hex(color)?
                } else {
                    return Err(format!(
                        "{} (or a colour as #rrggbb)",
                        unknown(color, COLORS)
                    ));
                }
            }
            Faces => {
                let one = [value.clone()];
                let faces = value.as_array().map_or(&one[..], Vec::as_slice);
                if faces.is_empty() {
                    return Err("names no face".into());
                }
                let mut out = String::from("(");
                for face in faces {
                    let face = face.as_str().ok_or("expected a face's name".to_owned())?;
                    if face.trim().is_empty() {
                        return Err("names no face".into());
                    }
                    let _ = write!(out, "{}, ", quote(face));
                }
                out + ")"
            }
        })
    }
}

/// That `word` is none of `words`, and which was likely meant.
fn unknown(word: &str, words: &[&str]) -> String {
    let terms: Vec<Term> = words.iter().map(|w| Term::value(*w)).collect();
    let meant = validate_enum(&terms, true, &fig::Value::Str(word.to_owned()))
        .issue()
        .and_then(|i| i.suggestion.clone());
    match meant {
        Some(m) => format!("“{word}” is not known: did you mean “{m}”?"),
        None => format!(
            "“{word}” is not known: expected one of {}",
            words.join(", ")
        ),
    }
}

/// The most a length may be, in points or in em: past any page, and well
/// within what Typst can lay out.
const LONGEST: f64 = 2000.0;

/// A length's number, and the length as Typst writes it.
fn length(s: &str) -> Result<(f64, String), String> {
    let s = s.trim();
    if s == "0" {
        return Ok((0.0, "0pt".into()));
    }
    let units = [
        ("pt", 1.0),
        ("mm", 2.835),
        ("cm", 28.35),
        ("in", 72.0),
        ("em", 12.0),
    ];
    let Some((unit, points)) = units.iter().find(|(u, _)| s.ends_with(u)) else {
        return Err(format!(
            "“{s}” is no length: expected a number and pt, mm, cm, in or em, as 12pt"
        ));
    };
    let n: f64 = s[..s.len() - unit.len()]
        .trim()
        .parse()
        .map_err(|_| format!("“{s}” is not a number followed by {unit}"))?;
    if !n.is_finite() || n < 0.0 || n * points > LONGEST {
        return Err(format!("“{s}” is out of range"));
    }
    Ok((n, format!("{n}{unit}")))
}

/// A colour as Typst writes it.
fn hex(s: &str) -> Result<String, String> {
    match s.strip_prefix('#') {
        Some(h) if matches!(h.len(), 3 | 6) && h.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Ok(format!("rgb(\"#{h}\")"))
        }
        _ => Err(format!("“{s}” is not a colour, as #rrggbb")),
    }
}

/// Text with places in it as a Typst array: a string for the text, and a
/// `(key, form)` for a place.
fn places(s: &str) -> Result<String, String> {
    let mut out = String::from("(");
    let mut rest = s;
    while !rest.is_empty() {
        let open = rest.find('{').unwrap_or(rest.len());
        let (text, after) = rest.split_at(open);
        if text.contains('}') {
            return Err(format!("“{s}” has a }} with no {{ before it"));
        }
        if !text.is_empty() {
            let _ = write!(out, "{}, ", quote(text));
        }
        let Some(after) = after.strip_prefix('{') else {
            break;
        };
        let (place, after) = after
            .split_once('}')
            .ok_or_else(|| format!("“{s}” has a {{ with no }} after it"))?;
        let (key, form) = match place.split_once('.') {
            Some((key, form)) if !FORMS.contains(&form) => {
                return Err(format!("{{{key}.…}}: {}", unknown(form, FORMS)));
            }
            Some((key, form)) => (key, form),
            None => (place, ""),
        };
        if key.trim().is_empty() || key.contains('{') {
            return Err(format!("“{s}” has a place that names nothing"));
        }
        let _ = write!(out, "({}, {}), ", quote(key.trim()), quote(form));
        rest = after;
    }
    Ok(out + ")")
}

/// `s` as a Typst string.
fn quote(s: &str) -> String {
    crate::typst_emit::quote(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong(toml: &str) -> String {
        format!("{:#}", Template::parse(toml, "toml").unwrap_err())
    }

    #[test]
    fn a_mistake_is_named_where_it_is_with_what_was_meant() {
        let e =
            wrong("label = \"X\"\n[boddy]\n[heading.1]\nwieght = \"bold\"\nalign = \"centre\"\n");
        assert!(
            e.contains("boddy: “boddy” is not known: did you mean “body”?"),
            "{e}"
        );
        assert!(
            e.contains("heading.1.wieght: “wieght” is not known: did you mean “weight”?"),
            "{e}"
        );
        assert!(
            e.contains("heading.1.align: “centre” is not known: did you mean “center”?"),
            "{e}"
        );
        assert!(wrong("[body]\n").contains("label: is missing"));
    }

    #[test]
    fn a_length_is_a_number_and_a_unit_within_reason() {
        for bad in [
            "12",
            "nanpt",
            "infpt",
            "1e300pt",
            "-1pt",
            "1fr",
            "12pt + 3pt",
            "50%",
        ] {
            assert!(length(bad).is_err(), "{bad}");
        }
        assert_eq!(length("0.50in").unwrap().1, "0.5in");
        assert_eq!(length("0").unwrap().1, "0pt");
        assert!(wrong("label = \"X\"\n[body]\nsize = \"0pt\"\n").contains("is no size"));
    }

    #[test]
    fn places_are_read_from_text() {
        assert_eq!(
            places("by {author.last}, {page}").unwrap(),
            r#"("by ", ("author", "last"), ", ", ("page", ""), )"#
        );
        assert_eq!(places("").unwrap(), "()");
        for bad in ["{", "}", "{}", "{author.lsat}", "a } b", "{a{b}"] {
            assert!(places(bad).is_err(), "{bad}");
        }
    }

    /// No text of the file's is Typst: each is a string, whatever it holds.
    #[test]
    fn a_files_text_is_quoted_wherever_it_goes() {
        let nasty = r#"\") #while true {} \""#;
        let toml = format!(
            "label = \"{nasty}\"\n[body]\nfont = \"{nasty}\"\n[list]\nmarker = \"{nasty}\"\n\
             [break]\ntext = \"{nasty}\"\n[page]\nnumbering = \"{nasty}\"\n"
        );
        let t = Template::parse(&toml, "toml").unwrap();
        // Every quote in the text is escaped, so none ends its string.
        assert_eq!(
            t.spec.matches(r#"\") #while true {} \""#).count(),
            5,
            "{}",
            t.spec
        );
    }
}
