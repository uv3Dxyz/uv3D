//! Small graph builder for expanding uv3D operations to Cycles primitives.
//! Keep connections typed and separate from user strings until the SDK call.
use super::*;

pub(super) type Endpoint = (usize, String);

#[derive(Default)]
pub(crate) struct Node {
    pub kind: &'static str,
    pub attrs: BTreeMap<String, String>,
    pub inputs: BTreeMap<String, Endpoint>,
    pub tiles: Vec<i32>,
    pub hit_fields: Vec<(String, String, bool)>,
}

pub(super) struct ShaderGraph {
    pub nodes: Vec<Node>,
    pub wb: renderer::Workbench,
    pub time: crate::timeline::ShaderTime,
    pub proxy: Proxy,
    pub animated: bool,
    pub warnings: Vec<String>,
    pub shading: BTreeMap<usize, (Endpoint, Endpoint)>,
}

pub(super) fn closure(e: &Endpoint) -> bool {
    matches!(
        e.1.as_str(),
        "closure" | "BSDF" | "BSSRDF" | "emission" | "background" | "holdout" | "volume"
    )
}

impl ShaderGraph {
    pub fn new(wb: renderer::Workbench, time: crate::timeline::ShaderTime, proxy: Proxy) -> Self {
        Self {
            nodes: vec![Node::default()],
            wb,
            time,
            proxy,
            animated: false,
            warnings: vec![],
            shading: BTreeMap::new(),
        }
    }
    pub fn link(&mut self, src: &Endpoint, to: usize, input: &str) {
        self.nodes[to].inputs.insert(input.to_owned(), src.clone());
    }
    pub fn node(&mut self, kind: &'static str, attrs: BTreeMap<String, String>) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            attrs,
            ..Default::default()
        });
        id
    }
    pub fn op(
        &mut self,
        kind: &'static str,
        attrs: &[(&str, &str)],
        links: &[(&str, &Endpoint)],
        out: &str,
    ) -> Endpoint {
        let id = self.node(
            kind,
            attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        );
        for &(name, src) in links {
            self.link(src, id, name);
        }
        (id, out.into())
    }
    pub fn field(&mut self, kind: &'static str, key: &str) -> Endpoint {
        self.op(kind, &[], &[], key)
    }
    pub fn hit_attribute(&mut self, ray: usize, name: &str, alpha: bool) -> Endpoint {
        let fields = &mut self.nodes[ray].hit_fields;
        if let Some((id, _, _)) = fields
            .iter()
            .find(|(_, value, a)| value == name && *a == alpha)
        {
            return (ray, id.clone());
        }
        let channel = if alpha { "alpha" } else { "vector" };
        let id = format!("hit_attr_{channel}_{}", fields.len());
        fields.push((id.clone(), name.into(), alpha));
        (ray, id)
    }

    pub fn scalar(&mut self, x: f32) -> Endpoint {
        self.op("value", &[("value", &x.to_string())], &[], "value")
    }
    pub fn color(&mut self, c: [f32; 3]) -> Endpoint {
        self.op(
            "color",
            &[("value", &format!("{} {} {}", c[0], c[1], c[2]))],
            &[],
            "color",
        )
    }
    pub fn literal(&mut self, v: &Value) -> Result<Endpoint, String> {
        if v.is_array() {
            Ok(self.color(std::array::from_fn(|i| {
                v[i].as_f64().unwrap_or_default() as f32
            })))
        } else if let Some(text) = v.as_str() {
            let x = text
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or("Connect text via String Length, Match String or String to Value")?;
            Ok(self.scalar(x))
        } else {
            Ok(self.scalar(v.as_f64().unwrap_or_else(|| f64::from(v == true)) as f32))
        }
    }
    pub fn math(&mut self, op: &str, a: &Endpoint, b: &Endpoint) -> Endpoint {
        self.op(
            "math",
            &[("math_type", op)],
            &[("value1", a), ("value2", b)],
            "value",
        )
    }
    pub fn unary(&mut self, op: &str, a: &Endpoint) -> Endpoint {
        self.op("math", &[("math_type", op)], &[("value1", a)], "value")
    }
    pub fn vec_math(&mut self, op: &str, a: &Endpoint, b: &Endpoint) -> Endpoint {
        self.op(
            "vector_math",
            &[("math_type", op)],
            &[("vector1", a), ("vector2", b)],
            if matches!(op, "dot_product" | "length" | "distance") {
                "value"
            } else {
                "vector"
            },
        )
    }
    pub fn component(&mut self, a: &Endpoint, c: &str) -> Endpoint {
        self.op("separate_xyz", &[], &[("vector", a)], c)
    }
    pub fn xyz(&mut self, v: &[Endpoint]) -> Endpoint {
        self.op(
            "combine_xyz",
            &[],
            &[("x", &v[0]), ("y", &v[1]), ("z", &v[2])],
            "vector",
        )
    }
    pub fn mix(&mut self, a: &Endpoint, b: &Endpoint, t: &Endpoint) -> Endpoint {
        if closure(a) || closure(b) {
            self.op(
                "mix_closure",
                &[],
                &[("fac", t), ("closure1", a), ("closure2", b)],
                "closure",
            )
        } else {
            self.op(
                "mix_vector",
                &[("use_clamp", "1")],
                &[("fac", t), ("a", a), ("b", b)],
                "result",
            )
        }
    }
    pub fn invert(&mut self, x: &Endpoint) -> Endpoint {
        let one = self.scalar(1.);
        self.math("subtract", &one, x)
    }
    pub fn clamp(&mut self, x: &Endpoint) -> Endpoint {
        self.op(
            "clamp",
            &[("min", "0"), ("max", "1")],
            &[("value", x)],
            "result",
        )
    }
    pub fn time(&mut self, frame: bool) -> Endpoint {
        self.animated = true;
        self.scalar(if frame {
            self.time.frame as f32
        } else {
            self.time.seconds
        })
    }
    pub fn finish(self) -> Result<Compiled, String> {
        if self.nodes[0].inputs.is_empty() {
            return Err("Connect a Cycles surface or volume".into());
        }
        if self.nodes.len() > 4096 {
            return Err("Cycles graph is too complex".into());
        }
        Ok(Compiled {
            nodes: self.nodes,
            animated: self.animated,
            warning: self.warnings.first().cloned(),
        })
    }
}
