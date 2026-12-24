//! Pin graph data for one synchronous Cycles call. The SDK sees immutable
//! arrays of nodes, properties and typed connections. User text is never parsed
//! as markup and filenames, multiline IES data and socket names travel unchanged.
use super::{CString, Slice, c_char};
use crate::material::cycles::Compiled;

type Text = *const c_char;

#[repr(C)]
struct Property {
    key: Text,
    value: Text,
}

#[repr(C)]
struct HitField {
    socket: Text,
    name: Text,
    alpha: u32,
}

#[repr(C)]
struct Node {
    kind: Text,
    props: Slice<Property>,
    tiles: Slice<i32>,
    hits: Slice<HitField>,
}

#[repr(C)]
struct Link {
    from: usize,
    to: usize,
    output: Text,
    input: Text,
}

#[repr(C)]
pub(super) struct Graph {
    nodes: Slice<Node>,
    links: Slice<Link>,
}

// Moving an inner Vec or CString does not move its allocation. These pools
// only append completed allocations and live through Session::wait.
#[derive(Default)]
pub(super) struct Shaders {
    strings: Vec<CString>,
    props: Vec<Vec<Property>>,
    hits: Vec<Vec<HitField>>,
    tiles: Vec<Vec<i32>>,
    nodes: Vec<Vec<Node>>,
    links: Vec<Vec<Link>>,
    pub graphs: Vec<Graph>,
    pub fields: Vec<Text>,
}

fn store<T>(pool: &mut Vec<Vec<T>>, data: Vec<T>) -> Slice<T> {
    let span = Slice::of(&data);
    if !data.is_empty() {
        pool.push(data);
    }
    span
}

impl Shaders {
    fn text(&mut self, value: impl Into<Vec<u8>>) -> Result<Text, String> {
        let s = CString::new(value).map_err(|_| "A Cycles value contains a NUL character")?;
        let ptr = s.as_ptr();
        self.strings.push(s);
        Ok(ptr)
    }

    pub fn new(names: &[String]) -> Result<Self, String> {
        let mut this = Self::default();
        for name in names {
            let field = this.text(format!("uv3d_{name}"))?;
            this.fields.push(field);
        }
        Ok(this)
    }

    pub fn add(&mut self, compiled: Compiled) -> Result<(), String> {
        let count = compiled.nodes.len();
        let mut nodes = Vec::with_capacity(count);
        let mut links = vec![];
        for (to, node) in compiled.nodes.into_iter().enumerate() {
            for (input, (from, output)) in node.inputs {
                if from >= count || from == 0 {
                    return Err("Invalid Cycles shader connection".into());
                }
                links.push(Link {
                    from,
                    to,
                    output: self.text(output)?,
                    input: self.text(input)?,
                });
            }
            // Index zero is the output already owned by Cycles.
            if to == 0 {
                continue;
            }
            let mut props = Vec::with_capacity(node.attrs.len());
            for (k, v) in node.attrs {
                props.push(Property {
                    key: self.text(k)?,
                    value: self.text(v)?,
                });
            }
            let mut hits = Vec::with_capacity(node.hit_fields.len());
            for (socket, name, alpha) in node.hit_fields {
                hits.push(HitField {
                    socket: self.text(socket)?,
                    name: self.text(name)?,
                    alpha: alpha.into(),
                });
            }
            nodes.push(Node {
                kind: self.text(node.kind)?,
                props: store(&mut self.props, props),
                tiles: store(&mut self.tiles, node.tiles),
                hits: store(&mut self.hits, hits),
            });
        }
        self.graphs.push(Graph {
            nodes: store(&mut self.nodes, nodes),
            links: store(&mut self.links, links),
        });
        Ok(())
    }
}
