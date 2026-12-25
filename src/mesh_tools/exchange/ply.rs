//! Header-driven PLY reader. Unknown scalar and list properties are consumed
//! in declaration order, including properties on elements we don't import.
use super::*;
use std::io::{BufRead, BufReader, Read};

#[derive(Clone, Copy)]
enum Scalar {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    F32,
    F64,
}
impl Scalar {
    fn parse(name: &str) -> Result<Self, String> {
        Ok(match name {
            "uchar" | "uint8" => Self::U8,
            "char" | "int8" => Self::I8,
            "ushort" | "uint16" => Self::U16,
            "short" | "int16" => Self::I16,
            "uint" | "uint32" => Self::U32,
            "int" | "int32" => Self::I32,
            "float" | "float32" => Self::F32,
            "double" | "float64" => Self::F64,
            _ => return Err(format!("Unsupported PLY property type {name}")),
        })
    }
    fn binary(self, r: &mut impl Read, little: bool) -> io::Result<f64> {
        macro_rules! read {
            ($t:ty) => {{
                let mut buf = [0; size_of::<$t>()];
                r.read_exact(&mut buf)?;
                if little {
                    <$t>::from_le_bytes(buf) as f64
                } else {
                    <$t>::from_be_bytes(buf) as f64
                }
            }};
        }
        Ok(match self {
            Self::U8 => read!(u8),
            Self::I8 => read!(i8),
            Self::U16 => read!(u16),
            Self::I16 => read!(i16),
            Self::U32 => read!(u32),
            Self::I32 => read!(i32),
            Self::F32 => read!(f32),
            Self::F64 => read!(f64),
        })
    }
}
struct Property {
    count: Option<Scalar>,
    kind: Scalar,
    name: String,
}
struct Element {
    name: String,
    n: usize,
    props: Vec<Property>,
}

fn natural(x: f64, limit: usize) -> Result<usize, String> {
    if x.fract() != 0. || x < 0. || x > limit as f64 {
        return Err("Invalid PLY count or index.".into());
    }
    Ok(x as usize)
}
pub(super) fn read(path: &Path) -> Result<Model, String> {
    let mut r = BufReader::with_capacity(
        256 * 1024,
        std::fs::File::open(path).map_err(|e| e.to_string())?,
    );
    let mut line = String::new();
    let mut elements: Vec<Element> = vec![];
    let mut format = None;
    let mut bytes = 0;
    loop {
        line.clear();
        let n = (&mut r)
            .take(65536)
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        bytes += n;
        if n == 0 || bytes > 1_048_576 {
            return Err("Invalid PLY header.".into());
        }
        let tokens: Vec<_> = line.split_whitespace().collect();
        if bytes == n && tokens != ["ply"] {
            return Err("Expected a PLY file.".into());
        }
        match tokens.as_slice() {
            ["ply"] | ["comment", ..] | ["obj_info", ..] | [] => {}
            [
                "format",
                f @ ("ascii" | "binary_little_endian" | "binary_big_endian"),
                "1.0",
            ] => format = Some((*f).to_owned()),
            ["element", name, count] => {
                let n = count.parse().map_err(|_| "Invalid PLY element count.")?;
                if n > 12_000_000 || (*name == "vertex" && n > max_vertices()) {
                    return Err("PLY exceeds mesh size limits.".into());
                }
                elements.push(Element {
                    name: (*name).into(),
                    n,
                    props: vec![],
                });
            }
            ["property", rest @ ..] => {
                let (count, kind, name) = match rest {
                    [kind, name] => (None, kind, name),
                    ["list", count, kind, name] => (Some(Scalar::parse(count)?), kind, name),
                    _ => return Err("Invalid PLY property.".into()),
                };
                elements
                    .last_mut()
                    .ok_or("Missing PLY element.")?
                    .props
                    .push(Property {
                        count,
                        kind: Scalar::parse(kind)?,
                        name: (*name).into(),
                    });
            }
            ["end_header"] => break,
            _ => return Err("Unsupported PLY header.".into()),
        }
    }
    let format = format.ok_or("Missing PLY format.")?;
    let ascii = format == "ascii";
    let little = format == "binary_little_endian";
    let mut model = Model::default();
    let mut tex = Vec::new();
    let mut corners = 0;
    for element in elements {
        let vertex = element.name == "vertex";
        let face = element.name == "face";
        if element.props.is_empty() && element.n > 0 {
            return Err("Missing PLY properties.".into());
        }
        if vertex
            && ["x", "y", "z"].iter().any(|&axis| {
                !element
                    .props
                    .iter()
                    .any(|p| p.name == axis && p.count.is_none())
            })
        {
            return Err("PLY needs x, y and z coordinates.".into());
        }
        let colored = vertex
            && element.props.iter().any(|p| {
                p.count.is_none() && matches!(p.name.as_str(), "red" | "green" | "blue" | "alpha")
            });
        if vertex {
            if model.points.len() + element.n > max_vertices() {
                return Err("PLY exceeds mesh size limits.".into());
            }
            model.points.reserve(element.n);
            if colored {
                model.colors.resize(model.points.len(), [255; 4]);
                model.colors.reserve(element.n);
            }
        }
        for _ in 0..element.n {
            line.clear();
            if ascii
                && (&mut r)
                    .take(8 * 1024 * 1024)
                    .read_line(&mut line)
                    .map_err(|e| e.to_string())?
                    == 0
            {
                return Err("Truncated ASCII PLY.".into());
            }
            let mut words = line.split_whitespace();
            let mut value = |kind: Scalar| -> Result<f64, String> {
                if ascii {
                    words
                        .next()
                        .and_then(|v| v.parse().ok())
                        .ok_or_else(|| "Invalid PLY value.".into())
                } else {
                    kind.binary(&mut r, little).map_err(|e| e.to_string())
                }
            };
            let mut p = [0f32; 3];
            let mut color = [255u8; 4];
            let mut ring = Polygon::new();
            tex.clear();
            for prop in &element.props {
                if let Some(count) = prop.count {
                    let n = natural(value(count)?, 1_000_000)?;
                    let indices =
                        face && matches!(prop.name.as_str(), "vertex_indices" | "vertex_index");
                    for _ in 0..n {
                        let x = value(prop.kind)?;
                        if indices {
                            ring.push(natural(x, max_vertices())? as u32);
                        } else if face && prop.name == "texcoord" {
                            tex.push(x as f32);
                        }
                    }
                } else {
                    let x = value(prop.kind)?;
                    if !vertex {
                        continue;
                    }
                    match prop.name.as_str() {
                        "x" => p[0] = x as f32,
                        "y" => p[1] = x as f32,
                        "z" => p[2] = x as f32,
                        "red" | "green" | "blue" | "alpha" => {
                            let k = match prop.name.as_str() {
                                "red" => 0,
                                "green" => 1,
                                "blue" => 2,
                                _ => 3,
                            };
                            let scale = match prop.kind {
                                Scalar::F32 | Scalar::F64 => 255.,
                                Scalar::U16 => 1. / 257.,
                                _ => 1.,
                            };
                            color[k] = (x * scale).round() as u8;
                        }
                        _ => {}
                    }
                }
            }
            if vertex {
                model.points.push(p);
                if colored {
                    model.colors.push(color);
                }
            }
            if face {
                corners += ring.len();
                if corners > renderer::corner_capacity() || ring.len() < 3 {
                    return Err("Invalid or oversized PLY face list.".into());
                }
                if !tex.is_empty() && tex.len() != 2 * ring.len() {
                    return Err("Invalid PLY texture coordinates.".into());
                }
                if !tex.is_empty() {
                    model.fill_missing_rings();
                    let base = model.uv.len() as u32;
                    model.uv.extend(tex.as_chunks::<2>().0);
                    model
                        .rings
                        .push((0..ring.len()).map(|i| Some(base + i as u32)).collect());
                }
                model.faces.push(ring);
            }
        }
    }
    if !model.colors.is_empty() {
        model.colors.resize(model.points.len(), [255; 4]);
    }
    if !model.uv.is_empty() {
        model.fill_missing_rings();
    }
    Ok(model)
}
