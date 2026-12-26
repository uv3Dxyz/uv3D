//! Resolve uniform graph values once, before compiling a shader for any engine.
//! Never splice text from a project into shader source.
use super::*;

const LIMIT: usize = 65536;
pub(super) fn handles(id: &str) -> bool {
    id.starts_with("FunctionNode")
        && (id.contains("String")
            || matches!(
                id,
                "FunctionNodeInputMenu" | "FunctionNodeInputSpecialCharacters"
            ))
}
fn string(x: &Value) -> String {
    match x {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        _ => x.to_string(),
    }
}
fn number(x: &Value) -> f64 {
    x.as_f64()
        .or_else(|| x.as_str()?.parse().ok())
        .unwrap_or_else(|| f64::from(x == true))
}
// Consume only a complete numeric prefix. In "12em", the e starts a unit,
// while in "12e-3m" it starts a valid exponent.
fn numeric_prefix(text: &str, integer_base: Option<u32>) -> &str {
    let unsigned = |s: &str| usize::from(s.starts_with(['+', '-']));
    let mut end = unsigned(text);
    if let Some(base) = integer_base {
        end += text[end..].chars().take_while(|c| c.is_digit(base)).count();
    } else {
        let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
        end += digits(&text[end..]);
        if text[end..].starts_with('.') {
            end += 1;
            end += digits(&text[end..]);
        }
        if text[end..].starts_with(['e', 'E']) {
            let start = end + 1 + unsigned(&text[end + 1..]);
            let n = digits(&text[start..]);
            if n > 0 {
                end = start + n;
            }
        }
    }
    &text[..end]
}
fn formatted(s: &str, items: &[String]) -> Result<String, String> {
    let mut next = 0;
    let mut result = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                if chars.as_str().starts_with('{') {
                    chars.next();
                    result.push('{');
                    continue;
                }
                let token = chars
                    .as_str()
                    .split_once('}')
                    .ok_or("Unclosed Format String field")?
                    .0;
                let (name, fmt) = token.split_once(':').unwrap_or((token, ""));
                let i = if name.is_empty() {
                    let i = next;
                    next += 1;
                    i
                } else {
                    name.parse()
                        .map_err(|_| "Use {} or {0} … {3} in Format String")?
                };
                let item = items.get(i).ok_or("Format String has four arguments")?;
                if let Some(dec) = fmt
                    .strip_prefix('.')
                    .and_then(|f| f.strip_suffix('f'))
                    .and_then(|d| d.parse::<usize>().ok())
                {
                    let x = item
                        .parse::<f64>()
                        .map_err(|_| "Expected a number in Format String")?;
                    result.push_str(&format!("{x:.precision$}", precision = dec.min(16)));
                } else {
                    result.push_str(item);
                }
                chars = chars.as_str()[token.len() + 1..].chars();
            }
            '}' => {
                if chars.as_str().starts_with('}') {
                    chars.next();
                }
                result.push('}');
            }
            _ => result.push(c),
        }
        if result.len() > LIMIT {
            return Err("Format String is too long".into());
        }
    }
    Ok(result)
}
fn integer(value: i64, base: u32) -> String {
    let mut mag = value.unsigned_abs();
    let mut digits = Vec::new();
    loop {
        digits.push(char::from_digit((mag % u64::from(base)) as u32, base).unwrap());
        mag /= u64::from(base);
        if mag == 0 {
            break;
        }
    }
    if value < 0 {
        digits.push('-');
    }
    digits.into_iter().rev().collect()
}
pub(crate) fn text_operation(
    id: &str,
    key: &str,
    data_type: &str,
    args: &BTreeMap<&str, Value>,
) -> Result<Value, String> {
    let val = |k: &str| args.get(k).unwrap_or(&Value::Null);
    let s = |k| string(val(k));
    let f = |k| number(val(k));
    let i = |k| f(k) as i64;
    let base = i("Base").clamp(2, 36) as u32;
    let text = s("String");

    let result = match id {
        "FunctionNodeStringLength" => json!(text.chars().count()),
        "FunctionNodeSetStringCase" => json!(match i("Case") {
            1 => text.to_lowercase(),
            2 => {
                let mut start = true;
                let mut result = String::new();
                for c in text.chars() {
                    if start {
                        result.extend(c.to_uppercase())
                    } else {
                        result.extend(c.to_lowercase())
                    }
                    start = c.is_whitespace();
                }
                result
            }
            _ => text.to_uppercase(),
        }),
        "FunctionNodeReverseString" => json!(text.chars().rev().collect::<String>()),
        "FunctionNodeSliceString" => {
            let pos = i("Position");
            let start = if pos < 0 {
                text.chars()
                    .count()
                    .saturating_sub(pos.unsigned_abs() as usize)
            } else {
                pos as usize
            };
            json!(
                text.chars()
                    .skip(start)
                    .take(i("Length").max(0) as usize)
                    .collect::<String>()
            )
        }
        "FunctionNodeReplaceString" => {
            let find = s("Find");
            let replace = s("Replace");
            if find.is_empty() {
                json!(text)
            } else {
                let len = text.len()
                    + text.matches(&find).count() * replace.len().saturating_sub(find.len());
                if len > LIMIT {
                    return Err("Replace String result too long".into());
                }
                json!(text.replace(&find, &replace))
            }
        }
        "FunctionNodeTrimString" => {
            let strip = s("Characters");
            let whitespace = f("Whitespace") != 0.;
            let trim = |c: char| strip.contains(c) || (whitespace && c.is_whitespace());
            let mut result = text.as_str();
            if i("Start") != 0 {
                result = result.trim_start_matches(trim)
            }
            if i("End") != 0 {
                result = result.trim_end_matches(trim)
            }
            json!(result)
        }
        "FunctionNodeFindInString" => {
            let pattern = s("Search");
            if key == "Count" {
                json!(text.matches(&pattern).count())
            } else {
                let hit = if i("Mode") == 1 {
                    text.rfind(&pattern)
                } else {
                    text.find(&pattern)
                };
                json!(hit.map_or(-1, |at| text[..at].chars().count() as i64))
            }
        }
        "FunctionNodeMatchString" => {
            let other = s("Key");
            json!(match i("Operation") {
                1 => text != other,
                2 => text.contains(&other),
                3 => text.starts_with(&other),
                4 => text.ends_with(&other),
                _ => text == other,
            })
        }
        "FunctionNodeStringToValue" => {
            let int = data_type == "INT";
            let raw = numeric_prefix(text.trim_start(), int.then_some(base));
            let parsed = if int {
                i64::from_str_radix(raw, base).ok().map(|x| x as f64)
            } else {
                raw.parse::<f64>().ok().filter(|x| x.is_finite())
            };
            if key == "Length" {
                json!(if parsed.is_some() { raw.len() } else { 0 })
            } else {
                json!(parsed.unwrap_or_default())
            }
        }
        "FunctionNodeValueToString" => {
            let mut digits = if data_type == "INT" {
                integer(i("Value"), base)
            } else {
                format!(
                    "{:.precision$}",
                    f("Value"),
                    precision = i("Decimals").clamp(0, 16) as usize
                )
            };
            let width = i("Padding").clamp(0, 1024) as usize;
            let len = digits
                .split('.')
                .next()
                .unwrap()
                .trim_start_matches('-')
                .len();
            digits.insert_str(
                usize::from(digits.starts_with('-')),
                &"0".repeat(width.saturating_sub(len)),
            );
            json!(digits)
        }
        "FunctionNodeFormatString" => {
            json!(formatted(&s("Format"), &["0", "1", "2", "3"].map(s))?)
        }

        _ => return Err(format!("Unknown text operation {id}")),
    };
    if result.as_str().is_some_and(|s| s.len() > LIMIT) {
        return Err("Text value exceeds 64 KiB".into());
    }
    Ok(result)
}
pub(super) struct Uniforms<'a> {
    tree: &'a Tree,
    links: BTreeMap<(usize, &'a str), &'a Link>,
    constants: BTreeMap<(usize, String), Value>,
}
impl<'a> Uniforms<'a> {
    pub(super) fn new(tree: &'a Tree) -> Self {
        Self {
            tree,
            links: tree
                .links
                .iter()
                .map(|l| ((l.to, l.input.as_str()), l))
                .collect(),
            constants: BTreeMap::new(),
        }
    }
    pub(super) fn constant_input(
        &mut self,
        id: usize,
        k: &str,
        depth: usize,
    ) -> Result<Value, String> {
        let n = &self.tree.nodes[id];
        if let Some(link) = self.links.get(&(id, k)) {
            self.constant(link.from, &link.output, depth + 1)
        } else {
            Ok(n.inputs
                .get(k)
                .or_else(|| {
                    n.spec()
                        .inputs
                        .iter()
                        .find(|p| p.key == k)
                        .map(|p| &p.value)
                })
                .cloned()
                .unwrap_or_default())
        }
    }
    pub(super) fn constant(&mut self, id: usize, key: &str, depth: usize) -> Result<Value, String> {
        if depth > 64 {
            return Err("Text graph is too deep".into());
        }
        let port = (id, key.to_owned());
        if let Some(value) = self.constants.get(&port) {
            return Ok(value.clone());
        }
        let n = &self.tree.nodes[id];
        let mut args = BTreeMap::new();
        for socket in &n.spec().inputs {
            let k = socket.key.as_str();
            if k != "__extend__" {
                args.insert(k, self.constant_input(id, k, depth)?);
            }
        }
        let val = |k: &str| args.get(k).unwrap_or(&Value::Null);
        let f = |k| number(val(k));
        let i = |k| f(k) as i64;
        let value = match n.id.as_str() {
            "FunctionNodeInputString" => n.setting("string").clone(),
            "FunctionNodeInputMenu" | "ShaderNodeValue" | "ShaderNodeRGB" => n
                .outputs
                .get(key)
                .or_else(|| {
                    n.spec()
                        .outputs
                        .iter()
                        .find(|p| p.key == key)
                        .map(|p| &p.value)
                })
                .cloned()
                .unwrap_or_default(),
            "FunctionNodeInputSpecialCharacters" => json!(if key == "Tab" { "\t" } else { "\n" }),
            "FunctionNodeInputInt" => n.setting("integer").clone(),
            "FunctionNodeInputBool" => n.setting("boolean").clone(),
            id if handles(id) => text_operation(id, key, n.mode("data_type"), &args)?,
            "NodeReroute" => val("Input").clone(),
            "NodeImplicitConversion" => val("Value").clone(),
            "GeometryNodeMenuSwitch" | "GeometryNodeIndexSwitch" => {
                val(if i("Menu") + i("Index") == 0 {
                    "Item_0"
                } else {
                    "Item_1"
                })
                .clone()
            }
            "GeometryNodeSwitch" => val(if i("Switch") == 0 { "False" } else { "True" }).clone(),
            "ShaderNodeMath" | "FunctionNodeIntegerMath" => {
                let (a, b) = (f("Value"), f("Value_001"));
                json!(match n.mode("operation") {
                    "ADD" => a + b,
                    "MULTIPLY" => a * b,
                    "SUBTRACT" => a - b,
                    "DIVIDE" if b != 0. => a / b,
                    _ => return Err("Use a uniform numeric value here".into()),
                })
            }
            _ => {
                return Err(format!(
                    "{} needs a uniform value for text or loop controls",
                    n.spec().name
                ));
            }
        };
        if value.as_str().is_some_and(|s| s.len() > LIMIT) {
            return Err("Text value exceeds 64 KiB".into());
        }
        self.constants.insert(port, value.clone());
        Ok(value)
    }
}
pub(in crate::material) fn inspect(tree: &Tree, id: usize) -> Option<String> {
    let node = &tree.nodes[id];
    if !handles(&node.id) {
        return None;
    }
    let mut branch = Uniforms::new(tree);
    Some(
        node.spec()
            .outputs
            .iter()
            .map(|socket| {
                let result = branch
                    .constant(id, &socket.key, 0)
                    .map(|v| string(&v))
                    .unwrap_or_else(|e| e);
                format!(
                    "{} · {}",
                    socket.name,
                    result.chars().take(240).collect::<String>()
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )
}
