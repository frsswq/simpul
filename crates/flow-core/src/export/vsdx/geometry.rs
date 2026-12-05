//! Visio `ShapeSheet` geometry outlines, row vertices, and connector path padding.

use crate::model::{Point, StepKind};

use super::package::{XmlWriter, num, write_cell_num};

#[derive(Debug, Clone, Copy)]
pub enum Outline {
    Box,
    Process,
    Decision,
    Subprocess,
    Start,
    End,
    Document,
    Top,
}

impl From<StepKind> for Outline {
    fn from(kind: StepKind) -> Self {
        match kind {
            StepKind::Process => Self::Process,
            StepKind::Decision => Self::Decision,
            StepKind::Subprocess => Self::Subprocess,
            StepKind::Start => Self::Start,
            StepKind::End => Self::End,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum RowKind {
    Move,
    Line,
    Arc,
}

impl RowKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Move => "MoveTo",
            Self::Line => "LineTo",
            Self::Arc => "ArcTo",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Vertex {
    pub kind: RowKind,
    pub x: f64,
    pub y: f64,
    pub a: Option<f64>,
}

pub fn outline_vertices(kind: Outline, width: f64, height: f64) -> Vec<Vertex> {
    match kind {
        Outline::Box | Outline::Process | Outline::Subprocess => vec![
            Vertex {
                kind: RowKind::Move,
                x: 0.0,
                y: 0.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 0.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.0,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.0,
                y: 0.0,
                a: None,
            },
        ],
        Outline::Decision => vec![
            Vertex {
                kind: RowKind::Move,
                x: 0.5,
                y: 0.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 0.5,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.5,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.0,
                y: 0.5,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.5,
                y: 0.0,
                a: None,
            },
        ],
        Outline::Start | Outline::End => {
            let r = if width > 0.0 {
                (height / 2.0 / width).min(0.5)
            } else {
                0.5
            };
            vec![
                Vertex {
                    kind: RowKind::Move,
                    x: r,
                    y: 0.0,
                    a: None,
                },
                Vertex {
                    kind: RowKind::Line,
                    x: 1.0 - r,
                    y: 0.0,
                    a: None,
                },
                Vertex {
                    kind: RowKind::Arc,
                    x: 1.0 - r,
                    y: 1.0,
                    a: Some(0.5),
                },
                Vertex {
                    kind: RowKind::Line,
                    x: r,
                    y: 1.0,
                    a: None,
                },
                Vertex {
                    kind: RowKind::Arc,
                    x: r,
                    y: 0.0,
                    a: Some(0.5),
                },
            ]
        }
        Outline::Top => vec![
            Vertex {
                kind: RowKind::Move,
                x: 0.0,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 1.0,
                a: None,
            },
        ],
        Outline::Document => vec![
            Vertex {
                kind: RowKind::Move,
                x: 0.0,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 1.0,
                a: None,
            },
            Vertex {
                kind: RowKind::Line,
                x: 1.0,
                y: 0.15,
                a: None,
            },
            Vertex {
                kind: RowKind::Arc,
                x: 0.5,
                y: 0.15,
                a: Some(-0.12),
            },
            Vertex {
                kind: RowKind::Arc,
                x: 0.0,
                y: 0.15,
                a: Some(0.12),
            },
            Vertex {
                kind: RowKind::Line,
                x: 0.0,
                y: 1.0,
                a: None,
            },
        ],
    }
}

/// Pad a polyline with midpoints in its first segment until it has at least `rows` points.
pub fn padded_path(points: &[Point], rows: usize) -> Vec<Point> {
    let mut padded = points.to_vec();
    while padded.len() >= 2 && padded.len() < rows {
        let a = padded[0];
        let b = padded[1];
        padded.insert(
            1,
            Point::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y)),
        );
    }
    padded
}

pub fn write_geometry_section(
    w: &mut XmlWriter,
    section_ix: usize,
    no_fill: bool,
    vertices: &[Vertex],
    width: f64,
    height: f64,
) -> std::io::Result<()> {
    let ix_s = section_ix.to_string();
    w.create_element("Section")
        .with_attributes([("N", "Geometry"), ("IX", ix_s.as_str())])
        .write_inner_content(|w| {
            write_cell_num(w, "NoFill", if no_fill { 1.0 } else { 0.0 }, None)?;
            write_cell_num(w, "NoLine", 0.0, None)?;
            write_cell_num(w, "NoShow", 0.0, None)?;
            write_cell_num(w, "NoSnap", 0.0, None)?;
            for (index, v) in vertices.iter().enumerate() {
                let row_ix = (index + 1).to_string();
                let xf = format!("Width*{}", num(v.x));
                let yf = format!("Height*{}", num(v.y));
                let af = v.a.map(|a| format!("Height*{}", num(a)));
                w.create_element("Row")
                    .with_attributes([("T", v.kind.as_str()), ("IX", row_ix.as_str())])
                    .write_inner_content(|w| {
                        write_cell_num(w, "X", v.x * width, Some(&xf))?;
                        write_cell_num(w, "Y", v.y * height, Some(&yf))?;
                        if let (Some(a), Some(a_formula)) = (v.a, af.as_deref()) {
                            write_cell_num(w, "A", a * height, Some(a_formula))?;
                        }
                        Ok(())
                    })?;
            }
            Ok(())
        })?;
    Ok(())
}

pub fn label_point_inches(points: &[Point]) -> Point {
    let [a, b, ..] = points else {
        return points.first().copied().unwrap_or(Point::ZERO);
    };
    let length = (b.x - a.x).hypot(b.y - a.y);
    let denom = if length > 1e-6 { length } else { 1.0 };
    let along = 0.25_f64.min(denom / 2.0);
    Point::new(
        a.x + ((b.x - a.x) / denom) * along,
        a.y + ((b.y - a.y) / denom) * along,
    )
}
