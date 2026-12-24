//! LM-63 Type C photometric profiles. The axes may be unevenly spaced.
use super::*;

pub(super) fn compile(node: &Shader, direction: &str, strength: &str, p: &mut Program) -> Expr {
    use std::io::Read;
    let mut source = String::new();
    if let Some(path) = &node.image {
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("ies"))
        {
            return Err("Select an .ies file".into());
        }
        std::fs::File::open(path)
            .and_then(|f| f.take(2 * 1024 * 1024).read_to_string(&mut source))
            .map_err(|e| format!("IES · {e}"))?;
    } else if !node.text.is_empty() {
        source.clone_from(&node.text)
    } else {
        return Err("Select a Type C IES profile".into());
    }
    let mut lines = source.lines();
    let tilt = lines
        .find(|l| l.trim().starts_with("TILT="))
        .ok_or("Invalid IES header")?;
    if tilt.trim() != "TILT=NONE" {
        return Err("IES preview requires TILT=NONE".into());
    }
    let mut data = lines.flat_map(|l| {
        l.split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
    });
    let mut read = || {
        data.next()
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|x| x.is_finite())
            .ok_or("Invalid or truncated IES data")
    };
    let header = (0..13).map(|_| read()).collect::<Result<Vec<_>, _>>()?;
    let (nv, nh) = (header[3] as usize, header[4] as usize);
    if !(2..=4096).contains(&nv) || !(1..=4096).contains(&nh) || nv * nh > 262144 || header[5] != 1.
    {
        return Err("Expected a Type C IES profile up to 262144 samples".into());
    }
    let start = p.values.len();
    let mut samples = Vec::with_capacity(nv + nh + nv * nh);
    for _ in 0..nv + nh + nv * nh {
        samples.push(read()?);
    }
    for axis in [&samples[..nv], &samples[nv..nv + nh]] {
        if axis.windows(2).any(|w| w[0] >= w[1]) {
            return Err("IES angles must increase".into());
        }
    }
    let peak = samples[nv + nh..]
        .iter()
        .copied()
        .fold(0., f32::max)
        .max(1e-8);
    for (i, s) in samples.into_iter().enumerate() {
        p.values.push([if i < nv + nh { s } else { s / peak }; 4]);
    }
    Ok(format!(
        "gray({strength}.x*ies_sample({direction},{start}u,{nv}u,{nh}u))"
    ))
}
