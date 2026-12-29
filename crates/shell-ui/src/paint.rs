//! Tiny premultiplied-alpha software paint used to build the icon atlas.
//!
//! This is deliberately small and pure: icons are generated once per theme/DPI
//! into a texture, so the Dock's idle path never repaints them on the CPU.

/// An RGBA colour with channels in 0..=1 and straight alpha.
pub type Rgba = [f32; 4];

pub const fn rgb(r: f32, g: f32, b: f32) -> Rgba {
    [r, g, b, 1.0]
}

pub fn mix(a: Rgba, b: Rgba, amount: f32) -> Rgba {
    let t = amount.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

/// Source-over composite straight-alpha `src` onto premultiplied `dst`.
pub fn over(dst: &mut [f32; 4], src: Rgba, coverage: f32) {
    let cover = coverage.clamp(0.0, 1.0);
    let alpha = src[3].clamp(0.0, 1.0) * cover;
    let keep = 1.0 - alpha;
    dst[0] = src[0] * alpha + dst[0] * keep;
    dst[1] = src[1] * alpha + dst[1] * keep;
    dst[2] = src[2] * alpha + dst[2] * keep;
    dst[3] = alpha + dst[3] * keep;
}

/// Antialiased coverage of a signed distance in physical pixels.
pub fn coverage(distance_px: f32) -> f32 {
    (0.5 - distance_px).clamp(0.0, 1.0)
}

pub fn rounded_rect(
    px: f32,
    py: f32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    radius: f32,
) -> f32 {
    let cx = (left + right) * 0.5;
    let cy = (top + bottom) * 0.5;
    let hx = (right - left) * 0.5 - radius;
    let hy = (bottom - top) * 0.5 - radius;
    let qx = (px - cx).abs() - hx.max(0.0);
    let qy = (py - cy).abs() - hy.max(0.0);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - radius
}

pub fn circle(px: f32, py: f32, cx: f32, cy: f32, radius: f32) -> f32 {
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - radius
}

pub fn segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, radius: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = (dx * dx + dy * dy).max(1e-5);
    let t = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
    ((px - (ax + dx * t)).powi(2) + (py - (ay + dy * t)).powi(2)).sqrt() - radius
}

/// A toothed gear with a centre hole.
#[allow(clippy::too_many_arguments)]
pub fn gear(px: f32, py: f32, cx: f32, cy: f32, root: f32, tip: f32, teeth: f32, hole: f32) -> f32 {
    let dx = px - cx;
    let dy = py - cy;
    let angle = dy.atan2(dx);
    let tooth = (angle * teeth).cos() * 0.5 + 0.5;
    let smooth = tooth * tooth * (3.0 - 2.0 * tooth);
    let outer = root + (tip - root) * smooth;
    let ring = (dx * dx + dy * dy).sqrt() - outer;
    ring.max(hole - (dx * dx + dy * dy).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_rectangle_is_inside_at_the_centre_and_out_at_the_corner() {
        assert!(rounded_rect(5.0, 5.0, 0.0, 0.0, 10.0, 10.0, 2.0) < 0.0);
        assert!(rounded_rect(0.0, 0.0, 0.0, 0.0, 10.0, 10.0, 2.0) > 0.0);
    }

    #[test]
    fn source_over_premultiplies() {
        let mut dst = [0.2, 0.1, 0.0, 0.5];
        over(&mut dst, [1.0, 0.0, 0.0, 0.5], 1.0);
        assert!((dst[0] - 0.6).abs() < 1e-6);
        assert!((dst[1] - 0.05).abs() < 1e-6);
        assert!((dst[3] - 0.75).abs() < 1e-6);
    }
}
