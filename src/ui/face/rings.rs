//! Ring segments: the ticks, the dot and the arcs of the watch face are
//! all pieces of rings, drawn with smooth edges.

use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;

/// Sine of 0 to 90 degrees, times 16384.
const SINE: [i32; 91] = [0, 286, 572, 857, 1143, 1428, 1713, 1997, 2280, 2563, 2845, 3126, 3406, 3686, 3964, 4240, 4516, 4790, 5063, 5334, 5604, 5872, 6138, 6402, 6664, 6924, 7182, 7438, 7692, 7943, 8192, 8438, 8682, 8923, 9162, 9397, 9630, 9860, 10087, 10311, 10531, 10749, 10963, 11174, 11381, 11585, 11786, 11982, 12176, 12365, 12551, 12733, 12911, 13085, 13255, 13421, 13583, 13741, 13894, 14044, 14189, 14330, 14466, 14598, 14726, 14849, 14968, 15082, 15191, 15296, 15396, 15491, 15582, 15668, 15749, 15826, 15897, 15964, 16026, 16083, 16135, 16182, 16225, 16262, 16294, 16322, 16344, 16362, 16374, 16382, 16384];

/// Sine of an angle in tenths of a degree, times 16384.
fn sine(tenths: i32) -> i32 {
    let a = tenths.rem_euclid(3600);
    let (a, sign) = if a >= 1800 { (a - 1800, -1) } else { (a, 1) };
    let a = if a > 900 { 1800 - a } else { a };
    let (whole, part) = ((a / 10) as usize, a % 10);
    let low = SINE[whole];
    let high = SINE[(whole + 1).min(90)];
    sign * (low + (high - low) * part / 10)
}

/// The direction of an angle (tenths of a degree, clockwise from twelve
/// o'clock) as a vector times 16384.
pub(in crate::ui) fn direction(tenths: i32) -> (i32, i32) {
    (sine(tenths), -sine(tenths + 900))
}

/// The rectangle a ring segment covers: centre, inner and outer radius,
/// from and to in tenths of a degree clockwise from twelve o'clock.
pub(super) fn segment_box(cx: i32, cy: i32, inner: i32, outer: i32, from: i32, to: i32) -> Rectangle {
    if to - from >= 3600 {
        return Rectangle::with_center(Point::new(cx, cy), Size::new(2 * outer as u32 + 3, 2 * outer as u32 + 3));
    }
    let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    let mut reach = |angle: i32, radius: i32| {
        let (dx, dy) = direction(angle);
        let (x, y) = (cx + dx * radius / 16384, cy + dy * radius / 16384);
        left = left.min(x);
        right = right.max(x);
        top = top.min(y);
        bottom = bottom.max(y);
    };
    for angle in [from, to] {
        reach(angle, inner);
        reach(angle, outer);
    }
    // Where the arc passes straight up, right, down or left it reaches
    // furthest.
    let mut quarter = from.div_euclid(900) * 900 + 900;
    while quarter < to {
        reach(quarter, outer);
        quarter += 900;
    }
    Rectangle::new(Point::new(left - 2, top - 2), Size::new((right - left + 5) as u32, (bottom - top + 5) as u32))
}

/// Fill a segment of a ring: centre, inner and outer radius, from and to
/// in tenths of a degree clockwise from twelve o'clock. Only the pixels
/// inside `clip` are looked at, and of those only the ones each row has
/// inside the ring. It goes out as runs of pixels along each row, which
/// is the cheapest thing to hand to the frame.
///
/// The edges are softened: a pixel the edge passes through gets the
/// colour in proportion to how much of it lies inside, in sixteen steps,
/// on the black background. Without that, curved and slanted edges show
/// as stairs.
#[allow(clippy::too_many_arguments)]
pub(in crate::ui) fn ring_segment<D: DrawTarget<Color = Rgb565>>(target: &mut D, clip: &Rectangle, cx: i32, cy: i32, inner: i32, outer: i32, from: i32, to: i32, color: Rgb565) {
    if to <= from {
        return;
    }
    let area = segment_box(cx, cy, inner, outer, from, to).intersection(clip);
    if area.is_zero_sized() {
        return;
    }
    let full = to - from >= 3600;
    // A segment of up to half a turn lies between two edges; a longer one
    // is everything that is not in the remaining, shorter one.
    let wide = !full && to - from > 1800;
    let (first, second) = if wide { (direction(to), direction(from)) } else { (direction(from), direction(to)) };
    let (inner2, outer2) = (inner * inner, outer * outer);
    // The softened edge reaches one pixel beyond the ring on either side.
    let (far, near) = (outer + 1, (inner - 1).max(0));
    let (far2, near2) = (far * far, near * near);
    // Inside these the ring's own edges are too far away to matter.
    let (solid_from, solid_to) = ((inner + 1) * (inner + 1), (outer - 1).max(0) * (outer - 1).max(0));
    let shades = shades(color);
    let (x0, x1) = (area.top_left.x, area.top_left.x + area.size.width as i32 - 1);
    // How far the ring reaches along a row, and how wide its hole is there.
    // Both change by little from one row to the next, so after the first
    // row they are stepped along instead of worked out afresh.
    let (mut reach, mut hole) = (-1, -1);
    for y in area.rows() {
        let dy = y - cy;
        if dy * dy > far2 {
            continue;
        }
        // Where this row crosses the ring: from -reach to +reach, less
        // the hole from -hole to +hole in the middle.
        let limit = far2 - dy * dy;
        if reach < 0 {
            reach = root(limit);
        }
        while reach * reach > limit {
            reach -= 1;
        }
        while (reach + 1) * (reach + 1) <= limit {
            reach += 1;
        }
        let limit = near2 - dy * dy;
        if limit <= 0 {
            hole = 0;
        } else {
            if hole < 0 {
                hole = root_up(limit);
            }
            while hole > 0 && (hole - 1) * (hole - 1) >= limit {
                hole -= 1;
            }
            while hole * hole < limit {
                hole += 1;
            }
        }
        let pieces = if hole == 0 { [(-reach, reach), (1, 0)] } else { [(-reach, -hole), (hole, reach)] };
        for (from_dx, to_dx) in pieces {
            let (first_x, last_x) = ((cx + from_dx).max(x0), (cx + to_dx).min(x1));
            // A run of pixels that get the same shade: where it began and
            // which shade (0 = nothing, 16 = the full colour).
            let mut run: (i32, i32) = (first_x, 0);
            for x in first_x..=last_x + 1 {
                let dx = x - cx;
                let shade = if x > last_x {
                    0
                } else {
                    // How much of the pixel lies inside, by each edge, in
                    // sixteenths; the scarcest one counts.
                    let d2 = dx * dx + dy * dy;
                    let mut inside = 16;
                    if d2 > solid_to {
                        inside = inside.min(8 - (d2 - outer2) * 8 / outer.max(1));
                    }
                    if inner > 0 && d2 < solid_from {
                        inside = inside.min(8 + (d2 - inner2) * 8 / inner);
                    }
                    if !full {
                        let by_first = 8 + ((first.0 * dy - first.1 * dx) >> 10);
                        let by_second = 8 + ((dx * second.1 - dy * second.0) >> 10);
                        let between = by_first.min(by_second).clamp(0, 16);
                        inside = inside.min(if wide { 16 - between } else { between });
                    }
                    inside.clamp(0, 16)
                };
                if shade != run.1 {
                    if run.1 != 0 && x > run.0 {
                        let _ = target.fill_solid(&Rectangle::new(Point::new(run.0, y), Size::new((x - run.0) as u32, 1)), shades[run.1 as usize]);
                    }
                    run = (x, shade);
                }
            }
        }
    }
}

/// `color` in seventeen strengths, from nothing (black) to all of it.
fn shades(color: Rgb565) -> [Rgb565; 17] {
    let mut out = [Rgb565::BLACK; 17];
    for (step, shade) in out.iter_mut().enumerate() {
        let part = |channel: u8| (channel as u32 * step as u32 + 8) / 16;
        *shade = Rgb565::new(part(color.r()) as u8, part(color.g()) as u8, part(color.b()) as u8);
    }
    out
}

/// The square root of `v`, rounded down.
fn root(v: i32) -> i32 {
    let v = v.max(0) as u32;
    let (mut result, mut bit) = (0u32, 1u32 << 30);
    let mut rest = v;
    while bit > rest {
        bit >>= 2;
    }
    while bit != 0 {
        if rest >= result + bit {
            rest -= result + bit;
            result = (result >> 1) + bit;
        } else {
            result >>= 1;
        }
        bit >>= 2;
    }
    result as i32
}

/// The square root of `v`, rounded up.
fn root_up(v: i32) -> i32 {
    let r = root(v);
    if r * r < v {
        r + 1
    } else {
        r
    }
}
