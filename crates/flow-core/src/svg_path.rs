//! SVG path parser converting path data (`M L H V C S Q T Z`) into closed polygons.
//!
//! Used by the Visio `.vsdx` exporter because Visio geometry sections do not support
//! cubic Bezier rows natively.

use thiserror::Error;

use crate::model::Point;

/// Number of straight segments per curve.
const CURVE_STEPS: usize = 8;

#[derive(Debug, Error)]
pub enum PathError {
    #[error("expected a number at token {0}")]
    ExpectedNumber(usize),
    #[error("unsupported SVG path command \"{0}\"")]
    UnsupportedCommand(char),
}

#[derive(Debug, Clone, Copy)]
enum Token {
    Cmd(char),
    Num(f64),
}

fn tokenize(data: &str) -> Vec<Token> {
    let bytes = data.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphabetic() {
            out.push(Token::Cmd(b as char));
            i += 1;
            continue;
        }
        if b == b'-' || b == b'+' || b == b'.' || b.is_ascii_digit() {
            let start = i;
            if bytes[i] == b'-' || bytes[i] == b'+' {
                i += 1;
            }
            let mut has_dot = false;
            while i < bytes.len() {
                if bytes[i].is_ascii_digit() {
                    i += 1;
                } else if bytes[i] == b'.' && !has_dot {
                    has_dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                let exp_start = i;
                i += 1;
                if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                    i += 1;
                }
                let digits_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i == digits_start {
                    i = exp_start;
                }
            }
            if let Ok(value) = data[start..i].parse::<f64>() {
                out.push(Token::Num(value));
            }
            continue;
        }
        i += 1;
    }
    out
}

fn cubic(p0: Point, p1: Point, p2: Point, p3: Point, t: f64) -> Point {
    let inv = 1.0 - t;
    let inv2 = inv * inv;
    let inv3 = inv2 * inv;
    let t2 = t * t;
    let t3 = t2 * t;
    Point::new(
        inv3 * p0.x + 3.0 * inv2 * t * p1.x + 3.0 * inv * t2 * p2.x + t3 * p3.x,
        inv3 * p0.y + 3.0 * inv2 * t * p1.y + 3.0 * inv * t2 * p2.y + t3 * p3.y,
    )
}

/// Flatten an SVG path string into closed polygons.
pub fn path_polygons(data: &str) -> Result<Vec<Vec<Point>>, PathError> {
    let list = tokenize(data);
    let mut polygons: Vec<Vec<Point>> = Vec::new();
    let mut current: Vec<Point> = Vec::new();
    let mut at = Point::ZERO;
    let mut start = Point::ZERO;
    let mut control: Option<Point> = None;
    let mut command = '\0';
    let mut index = 0usize;

    let next_num = |idx: &mut usize| -> Result<f64, PathError> {
        match list.get(*idx) {
            Some(Token::Num(v)) => {
                *idx += 1;
                Ok(*v)
            }
            _ => Err(PathError::ExpectedNumber(*idx)),
        }
    };

    let next_point = |idx: &mut usize, relative: bool, cur_at: Point| -> Result<Point, PathError> {
        let x = next_num(idx)?;
        let y = next_num(idx)?;
        Ok(if relative {
            Point::new(cur_at.x + x, cur_at.y + y)
        } else {
            Point::new(x, y)
        })
    };

    let close = |current: &mut Vec<Point>, polygons: &mut Vec<Vec<Point>>| {
        if current.len() > 2 {
            polygons.push(std::mem::take(current));
        } else {
            current.clear();
        }
    };

    let push_curve = |current: &mut Vec<Point>,
                      at: &mut Point,
                      control: &mut Option<Point>,
                      c1: Point,
                      c2: Point,
                      end: Point| {
        for step in 1..=CURVE_STEPS {
            let t = step as f64 / CURVE_STEPS as f64;
            current.push(cubic(*at, c1, c2, end, t));
        }
        *control = Some(c2);
        *at = end;
    };

    while index < list.len() {
        if let Token::Cmd(c) = list[index] {
            command = c;
            index += 1;
            if command == 'Z' || command == 'z' {
                close(&mut current, &mut polygons);
                at = start;
                control = None;
                continue;
            }
        }
        let relative = command.is_ascii_lowercase();
        match command.to_ascii_uppercase() {
            'M' => {
                close(&mut current, &mut polygons);
                at = next_point(&mut index, relative, at)?;
                start = at;
                current.push(at);
                control = None;
                command = if relative { 'l' } else { 'L' };
            }
            'L' => {
                at = next_point(&mut index, relative, at)?;
                current.push(at);
                control = None;
            }
            'H' => {
                let x = next_num(&mut index)?;
                at = Point::new(if relative { at.x + x } else { x }, at.y);
                current.push(at);
                control = None;
            }
            'V' => {
                let y = next_num(&mut index)?;
                at = Point::new(at.x, if relative { at.y + y } else { y });
                current.push(at);
                control = None;
            }
            'C' => {
                let c1 = next_point(&mut index, relative, at)?;
                let c2 = next_point(&mut index, relative, at)?;
                let end = next_point(&mut index, relative, at)?;
                push_curve(&mut current, &mut at, &mut control, c1, c2, end);
            }
            'S' => {
                let c1 = control.map_or(at, |ctrl| {
                    Point::new(2.0 * at.x - ctrl.x, 2.0 * at.y - ctrl.y)
                });
                let c2 = next_point(&mut index, relative, at)?;
                let end = next_point(&mut index, relative, at)?;
                push_curve(&mut current, &mut at, &mut control, c1, c2, end);
            }
            'Q' | 'T' => {
                let q = if command.eq_ignore_ascii_case(&'Q') {
                    next_point(&mut index, relative, at)?
                } else {
                    control.map_or(at, |ctrl| {
                        Point::new(2.0 * at.x - ctrl.x, 2.0 * at.y - ctrl.y)
                    })
                };
                let end = next_point(&mut index, relative, at)?;
                let c1 = Point::new(
                    at.x + (2.0 / 3.0) * (q.x - at.x),
                    at.y + (2.0 / 3.0) * (q.y - at.y),
                );
                let c2 = Point::new(
                    end.x + (2.0 / 3.0) * (q.x - end.x),
                    end.y + (2.0 / 3.0) * (q.y - end.y),
                );
                push_curve(&mut current, &mut at, &mut control, c1, c2, end);
                control = Some(q);
            }
            other => return Err(PathError::UnsupportedCommand(other)),
        }
    }
    close(&mut current, &mut polygons);
    Ok(polygons)
}
