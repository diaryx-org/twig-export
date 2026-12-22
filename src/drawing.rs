//! What a tile draws ([`crate::tiles`]), as a plain list a renderer can go
//! through: runs of glyphs, paths, clips.
//!
//! A host that draws tiles on a screen can have each as an SVG
//! ([`crate::pdf::Layout::tile_svg`]), which is text to write, read back and
//! turn into outlines again at every edit. This is the same picture without
//! the round trip, and its text is still text: glyphs of a face, for a
//! renderer to draw from its own cache of them.
//!
//! It covers what a page of writing is made of: text, rules, boxes, a
//! table's lines, a clip, in plain colours. A tile with anything else in it
//! (a picture, a gradient, an emoji) has no drawing, and is drawn from its
//! SVG.

use typst::layout::{Abs, Frame, FrameItem, Transform};
use typst::text::{FontInstance, TextItem};
use typst::visualize::{Curve, CurveItem, FillRule, FixedStroke, Geometry, Paint, Shape};

/// An affine transform, as the matrix `[a b c d e f]` of SVG and PDF.
pub type Matrix = [f64; 6];
/// Red, green, blue and alpha in sRGB, not premultiplied, 0 to 1.
pub type Rgba = [f32; 4];

/// What a tile draws, in order, in points from its top left, down.
#[derive(Clone, Debug, Default)]
pub struct Drawing {
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub enum Item {
    /// Glyphs of one face, one size and one colour.
    Glyphs {
        face: Face,
        size: f64,
        fill: Rgba,
        glyphs: Vec<Placed>,
        transform: Matrix,
    },
    /// A path, filled, stroked, or both, in that order.
    Path {
        path: Vec<Segment>,
        fill: Option<Fill>,
        stroke: Option<Stroke>,
        transform: Matrix,
    },
    /// Draw what follows inside `path` only, up to the matching `Unclip`.
    Clip {
        path: Vec<Segment>,
        transform: Matrix,
    },
    Unclip,
}

/// A glyph by its index in its face, and where its origin is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub id: u16,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Move([f64; 2]),
    Line([f64; 2]),
    Cubic([f64; 2], [f64; 2], [f64; 2]),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub color: Rgba,
    pub even_odd: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub color: Rgba,
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    pub miter_limit: f64,
    /// Lengths drawn and left out by turns, and how far in they start.
    pub dash: Option<(Vec<f64>, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

/// A font at one place on its axes of variation. Cheap to clone; as bytes,
/// it is its font's file.
#[derive(Clone)]
pub struct Face(FontInstance);

impl Face {
    /// Which font of its file it is, if the file is a collection.
    pub fn index(&self) -> u32 {
        self.0.font().index()
    }

    /// Where it is on each of its font's axes, in the file's order, as
    /// OpenType normalizes them (2.14 fixed point); empty if it has none.
    pub fn coords(&self) -> Vec<i16> {
        self.0
            .ttf()
            .variation_coordinates()
            .iter()
            .map(|c| c.get())
            .collect()
    }
}

impl AsRef<[u8]> for Face {
    fn as_ref(&self) -> &[u8] {
        self.0.font().data()
    }
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.font().fmt(f)
    }
}

/// What `frame` draws, if all of it can be said.
pub(crate) fn drawing(frame: &Frame) -> Option<Drawing> {
    let mut out = Drawing::default();
    walk(frame, Transform::identity(), &mut out.items)?;
    Some(out)
}

fn walk(frame: &Frame, ts: Transform, out: &mut Vec<Item>) -> Option<()> {
    for (pos, item) in frame.items() {
        let ts = ts.pre_concat(Transform::translate(pos.x, pos.y));
        match item {
            FrameItem::Group(group) => {
                let ts = ts.pre_concat(group.transform);
                if let Some(clip) = &group.clip {
                    out.push(Item::Clip {
                        path: curve(clip),
                        transform: matrix(ts),
                    });
                }
                walk(&group.frame, ts, out)?;
                if group.clip.is_some() {
                    out.push(Item::Unclip);
                }
            }
            FrameItem::Text(text) => out.push(glyphs(text, ts)?),
            FrameItem::Shape(shape, _) => out.push(path(shape, ts)?),
            FrameItem::Image(..) => return None,
            FrameItem::Link(..) | FrameItem::Tag(_) => {}
        }
    }
    Some(())
}

fn glyphs(text: &TextItem, ts: Transform) -> Option<Item> {
    use typst::text::color::should_outline;
    if text.stroke.is_some() {
        return None;
    }
    let (mut x, mut y) = (Abs::zero(), Abs::zero());
    let mut glyphs = Vec::with_capacity(text.glyphs.len());
    for g in &text.glyphs {
        if !should_outline(&text.font, ttf_parser::GlyphId(g.id)) {
            return None;
        }
        // A font's coordinates go up, a page's down.
        glyphs.push(Placed {
            id: g.id,
            x: (x + g.x_offset.at(text.size)).to_pt(),
            y: -(y + g.y_offset.at(text.size)).to_pt(),
        });
        x += g.x_advance.at(text.size);
        y += g.y_advance.at(text.size);
    }
    Some(Item::Glyphs {
        face: Face(text.font.clone()),
        size: text.size.to_pt(),
        fill: color(&text.fill)?,
        glyphs,
        transform: matrix(ts),
    })
}

fn path(shape: &Shape, ts: Transform) -> Option<Item> {
    let path = match &shape.geometry {
        Geometry::Line(to) => vec![
            Segment::Move([0.0, 0.0]),
            Segment::Line([to.x.to_pt(), to.y.to_pt()]),
        ],
        Geometry::Rect(size) => curve(&Curve::rect(*size)),
        Geometry::Curve(c) => curve(c),
    };
    let fill = match &shape.fill {
        Some(paint) => Some(Fill {
            color: color(paint)?,
            even_odd: shape.fill_rule == FillRule::EvenOdd,
        }),
        None => None,
    };
    let stroke = match &shape.stroke {
        // Typst's own renderers draw none for one of no width.
        Some(s) if s.thickness > Abs::zero() => Some(stroke(s)?),
        _ => None,
    };
    Some(Item::Path {
        path,
        fill,
        stroke,
        transform: matrix(ts),
    })
}

fn stroke(s: &FixedStroke) -> Option<Stroke> {
    use typst::visualize::{LineCap, LineJoin};
    Some(Stroke {
        color: color(&s.paint)?,
        width: s.thickness.to_pt(),
        cap: match s.cap {
            LineCap::Butt => Cap::Butt,
            LineCap::Round => Cap::Round,
            LineCap::Square => Cap::Square,
        },
        join: match s.join {
            LineJoin::Miter => Join::Miter,
            LineJoin::Round => Join::Round,
            LineJoin::Bevel => Join::Bevel,
        },
        miter_limit: s.miter_limit.get(),
        dash: s.dash.as_ref().map(|d| {
            let lengths = d.array.iter().map(|l| l.to_pt()).collect();
            (lengths, d.phase.to_pt())
        }),
    })
}

fn curve(c: &Curve) -> Vec<Segment> {
    let at = |p: &typst::layout::Point| [p.x.to_pt(), p.y.to_pt()];
    c.0.iter()
        .map(|item| match item {
            CurveItem::Move(p) => Segment::Move(at(p)),
            CurveItem::Line(p) => Segment::Line(at(p)),
            CurveItem::Cubic(a, b, c) => Segment::Cubic(at(a), at(b), at(c)),
            CurveItem::Close => Segment::Close,
        })
        .collect()
}

fn color(paint: &Paint) -> Option<Rgba> {
    match paint {
        // `to_vec4` would be its parts in the space it is written in.
        Paint::Solid(c) => {
            let c = c.to_rgb();
            Some([c.red, c.green, c.blue, c.alpha])
        }
        Paint::Gradient(_) | Paint::Tiling(_) => None,
    }
}

fn matrix(t: Transform) -> Matrix {
    [
        t.sx.get(),
        t.ky.get(),
        t.kx.get(),
        t.sy.get(),
        t.tx.to_pt(),
        t.ty.to_pt(),
    ]
}
