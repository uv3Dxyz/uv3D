//! Shared by the Windows resource compiler and the in-app logo.
pub const ACCENT: [u8; 3] = [176, 150, 255];

// All dimensions are relative to half the icon height.
const COS_30: f32 = 0.866_025_4;
const OUTER: f32 = 0.85;
const STROKE: f32 = 0.135;

// Project onto a 30-degree edge. Its far end (positive distance along the
// edge) is where a spoke meets the outline. Keep the three other corners
// and the central junction soft, with a tighter radius on both sides of each spoke.
fn inside(x: f32, y: f32, apothem: f32, diamond: bool) -> bool {
    let along = COS_30 * x - 0.5 * y;
    let radius = match (diamond, along > 0.) {
        (false, false) => 0.21,
        (false, true) => 0.11,
        (true, false) => 0.075,
        (true, true) => 0.012,
    };
    let core = apothem - radius;
    let normal = (0.5 * x + COS_30 * y - core).max(0.);
    let end = core / (2. * COS_30);
    let excess = along - along.clamp(-end, if diamond { 3. * end } else { end });
    normal * normal + excess * excess <= radius * radius
}

fn on_edge(x: f32, y: f32) -> bool {
    // Fold the three identical openings onto the top one.
    let x = x.abs();
    let (x, height) = if -y * COS_30 >= x * 0.5 {
        (x, -y)
    } else {
        ((COS_30 * y - 0.5 * x).abs(), COS_30 * x + 0.5 * y)
    };
    let inner = (OUTER - 1.5 * STROKE) * 0.5;
    let center = (inner + STROKE * 0.5) / COS_30;
    inside(x, height, OUTER, false) && !inside(x, (height - center).abs(), inner, true)
}

pub fn cube_rgba(size: usize) -> Vec<u8> {
    // Supersample at the destination resolution. IconData uses straight alpha.
    const AA: usize = 6;
    let [r, g, b] = ACCENT;
    let coord = |i: usize| (i as f32 + 0.5) * (2. / (size * AA) as f32) - 1.;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let mut coverage = 0;
            for dy in 0..AA {
                for dx in 0..AA {
                    if on_edge(coord(x * AA + dx), coord(y * AA + dy)) {
                        coverage += 1;
                    }
                }
            }
            let alpha = (coverage * 255 / (AA * AA)) as u8;
            rgba.extend(if alpha == 0 { [0; 4] } else { [r, g, b, alpha] });
        }
    }
    rgba
}
