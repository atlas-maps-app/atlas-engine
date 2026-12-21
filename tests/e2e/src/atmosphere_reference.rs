//! Independent single-scattering reference for the atmosphere, in `f64`, in
//! ECEF metres.
//!
//! The shader marches in "unit space" (ECEF scaled so the ellipsoid is the
//! unit sphere), in `f32`, with a fixed cheap quadrature. This module shares
//! none of that:
//!
//! - rays are straight lines in ECEF metres from the pinhole camera;
//! - the ground and the planet's shadow come from exact ray/ellipsoid
//!   intersection in ECEF (`atlas_geo::ray_ellipsoid` and the ellipsoid's
//!   quadric);
//! - every sample's altitude is its geodetic height from
//!   `atlas_geo::ecef_to_geodetic`;
//! - the physical model ([`EARTH`]) is written out from the literature cited
//!   in `docs/parts/atmosphere.md`, not copied from the shader;
//! - the integrals use 4-point Gauss-Legendre panels whose length follows
//!   the local scale of the density, cut at every point where the integrand
//!   has a kink (lowest point of the ray, the ozone layer's corners, the top,
//!   the planet's shadow), so they converge fast; [`Quadrature::refine`]
//!   shrinks every panel, and the tests prove convergence by doubling it.

use atlas_frame::View;
use atlas_geo::{WGS84_A, WGS84_B, ecef_to_geodetic, ray_ellipsoid, surface_normal};
use atlas_math::DVec3;
use core::f64::consts::PI;

/// The atmosphere's physical model. Lengths in metres, coefficients per
/// metre at the ground, channels (R, G, B) at 680, 550 and 440 nm.
#[derive(Clone, Copy, Debug)]
pub struct Model {
    /// Top of the atmosphere, metres above the ellipsoid; nothing above it.
    pub top: f64,
    pub rayleigh_scattering: [f64; 3],
    pub rayleigh_scale_height: f64,
    pub mie_scattering: f64,
    pub mie_extinction: f64,
    pub mie_scale_height: f64,
    /// Henyey-Greenstein asymmetry.
    pub mie_g: f64,
    pub ozone_absorption: [f64; 3],
    /// Ozone is a tent: 1 at `ozone_peak`, 0 at `ozone_peak ± ozone_half_width`.
    pub ozone_peak: f64,
    pub ozone_half_width: f64,
    /// Lambertian ground.
    pub ground_albedo: [f64; 3],
}

/// Earth as documented: Bruneton 2017 / Hillaire 2020 parameters (Rayleigh
/// 1.24062e-6 / λ⁴ with λ in µm; Mie β_ext = 5.328e-3 / 1200 m with single
/// scattering albedo 0.9; ozone tent 10-25-40 km), a 100 km shell, and the
/// globe's constant ocean-like albedo.
pub const EARTH: Model = Model {
    top: 100_000.0,
    rayleigh_scattering: [5.802e-6, 13.558e-6, 33.1e-6],
    rayleigh_scale_height: 8_000.0,
    mie_scattering: 3.996e-6,
    mie_extinction: 4.440e-6,
    mie_scale_height: 1_200.0,
    mie_g: 0.8,
    ozone_absorption: [0.650e-6, 1.881e-6, 0.085e-6],
    ozone_peak: 25_000.0,
    ozone_half_width: 15_000.0,
    ground_albedo: [0.020, 0.060, 0.140],
};

impl Model {
    /// Relative densities (Rayleigh, Mie, ozone) at geodetic height `h`.
    pub fn density(&self, h: f64) -> [f64; 3] {
        if h > self.top {
            return [0.0; 3];
        }
        [
            (-h / self.rayleigh_scale_height).exp(),
            (-h / self.mie_scale_height).exp(),
            (1.0 - (h - self.ozone_peak).abs() / self.ozone_half_width).max(0.0),
        ]
    }

    /// Extinction optical depth per channel of the columns (Rayleigh, Mie,
    /// ozone), each in metres of ground-level density.
    pub fn optical_depth(&self, column: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|c| self.rayleigh_scattering[c] * column[0] + self.mie_extinction * column[1] + self.ozone_absorption[c] * column[2])
    }

    pub fn transmittance(&self, column: [f64; 3]) -> [f64; 3] {
        self.optical_depth(column).map(|t| (-t).exp())
    }

    /// Heights at which a profile has a kink or ends.
    fn kinks(&self) -> [f64; 4] {
        [self.ozone_peak - self.ozone_half_width, self.ozone_peak, self.ozone_peak + self.ozone_half_width, self.top]
    }

    /// Vertical columns from the ground to the top, in closed form.
    pub fn vertical_column(&self) -> [f64; 3] {
        [
            self.rayleigh_scale_height * (1.0 - (-self.top / self.rayleigh_scale_height).exp()),
            self.mie_scale_height * (1.0 - (-self.top / self.mie_scale_height).exp()),
            self.ozone_half_width,
        ]
    }
}

/// Rayleigh phase function, per steradian; `mu` is the cosine of the angle
/// between the direction of view and the direction to the sun.
pub fn rayleigh_phase(mu: f64) -> f64 {
    3.0 / (16.0 * PI) * (1.0 + mu * mu)
}

/// Henyey-Greenstein phase function, per steradian; forward peak at `mu = 1`.
pub fn henyey_greenstein(g: f64, mu: f64) -> f64 {
    (1.0 - g * g) / (4.0 * PI * (1.0 + g * g - 2.0 * g * mu).powf(1.5))
}

/// How finely the integrals are cut. `refine = 2` halves every panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quadrature {
    pub refine: f64,
}

impl Quadrature {
    pub const DEFAULT: Self = Self { refine: 1.0 };
    pub fn doubled(self) -> Self {
        Self { refine: self.refine * 2.0 }
    }
}

/// Panel size at `refine = 1`: the height may change by at most
/// `PANEL_DH + PANEL_DH_REL * h` across a panel (a fraction of the local
/// scale height of what is still dense there), and a panel is never longer
/// than `PANEL_DS`.
const PANEL_DH: f64 = 1_000.0;
const PANEL_DH_REL: f64 = 0.15;
const PANEL_DS: f64 = 50_000.0;

const GL4_X: [f64; 4] = [-0.861_136_311_594_052_6, -0.339_981_043_584_856_3, 0.339_981_043_584_856_3, 0.861_136_311_594_052_6];
const GL4_W: [f64; 4] = [0.347_854_845_137_453_9, 0.652_145_154_862_546_1, 0.652_145_154_862_546_1, 0.347_854_845_137_453_9];

/// A straight line in ECEF metres; `d` is a unit vector.
#[derive(Clone, Copy, Debug)]
struct Line {
    o: DVec3,
    d: DVec3,
}

impl Line {
    fn at(&self, s: f64) -> DVec3 {
        self.o + self.d * s
    }
    fn height(&self, s: f64) -> f64 {
        ecef_to_geodetic(self.at(s)).height
    }
    /// Geodetic height and its derivative along the line. Outside the
    /// ellipsoid the height is the distance to it, whose gradient is the
    /// normal at the foot point.
    fn height_and_rate(&self, s: f64) -> (f64, f64) {
        let g = ecef_to_geodetic(self.at(s));
        (g.height, surface_normal(g.lat, g.lon).dot(self.d))
    }
    /// Parameters where the line enters and leaves the sphere of radius `r`
    /// about the Earth's centre.
    fn sphere(&self, r: f64) -> Option<(f64, f64)> {
        let b = self.o.dot(self.d);
        let c = self.o.length_squared() - r * r;
        let disc = b * b - c;
        if disc <= 0.0 {
            return None;
        }
        let sq = disc.sqrt();
        Some((-b - sq, -b + sq))
    }
}

/// Every point of the atmosphere lies inside this sphere: |p| ≤ a + h.
fn bounding_radius(m: &Model) -> f64 {
    WGS84_A + m.top + 1_000.0
}

/// Root of a monotone function bracketed by [a, b] (Illinois variant of the
/// false-position method).
fn root(f: impl Fn(f64) -> f64, mut a: f64, mut b: f64, f_tol: f64) -> f64 {
    let (mut fa, mut fb) = (f(a), f(b));
    if fa.abs() <= f_tol {
        return a;
    }
    if fb.abs() <= f_tol {
        return b;
    }
    let mut last = 0i8;
    for _ in 0..200 {
        let c = (a * fb - b * fa) / (fb - fa);
        let fc = f(c);
        if fc.abs() <= f_tol || (b - a).abs() <= 1e-9 {
            return c;
        }
        if (fc < 0.0) == (fa < 0.0) {
            a = c;
            fa = fc;
            if last == -1 {
                fb *= 0.5;
            }
            last = -1;
        } else {
            b = c;
            fb = fc;
            if last == 1 {
                fa *= 0.5;
            }
            last = 1;
        }
    }
    0.5 * (a + b)
}

/// Cuts [s0, s1] into pieces on which the height is monotone and every
/// profile is smooth, plus cuts at `extra`.
fn pieces(m: &Model, line: &Line, s0: f64, s1: f64, extra: &[f64]) -> Vec<f64> {
    let mut turns = vec![s0];
    // The height (distance to a convex body) is convex along a line, so it
    // has one lowest point.
    let (_, r0) = line.height_and_rate(s0);
    let (_, r1) = line.height_and_rate(s1);
    if r0 < 0.0 && r1 > 0.0 {
        turns.push(root(|s| line.height_and_rate(s).1, s0, s1, 1e-13));
    }
    turns.push(s1);
    let mut cuts = turns.clone();
    for w in turns.windows(2) {
        let (ha, hb) = (line.height(w[0]), line.height(w[1]));
        for k in m.kinks() {
            if (ha - k) * (hb - k) < 0.0 {
                cuts.push(root(|s| line.height(s) - k, w[0], w[1], 1e-7));
            }
        }
    }
    cuts.extend(extra.iter().copied().filter(|&s| s > s0 && s < s1));
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    cuts
}

/// Calls `panel(a, b)` for consecutive panels that cover [s0, s1].
fn walk(line: &Line, s0: f64, s1: f64, q: Quadrature, mut panel: impl FnMut(f64, f64)) {
    let mut s = s0;
    while s < s1 {
        let (h, rate) = line.height_and_rate(s);
        let dh = (PANEL_DH + PANEL_DH_REL * h.max(0.0)) / q.refine;
        let len = (PANEL_DS / q.refine).min(dh / rate.abs().max(1e-12));
        let mut e = s + len;
        if e > s1 - 0.25 * len {
            e = s1;
        }
        panel(s, e);
        s = e;
    }
}

fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Columns (Rayleigh, Mie, ozone) along [a, b] of `line`, one 4-point
/// Gauss-Legendre panel.
fn panel_column(m: &Model, line: &Line, a: f64, b: f64) -> [f64; 3] {
    let (c, half) = (0.5 * (a + b), 0.5 * (b - a));
    let mut col = [0.0; 3];
    for i in 0..4 {
        let rho = m.density(line.height(c + half * GL4_X[i]));
        for k in 0..3 {
            col[k] += GL4_W[i] * half * rho[k];
        }
    }
    col
}

/// Columns along [s0, s1] of `line`.
fn column(m: &Model, line: &Line, s0: f64, s1: f64, q: Quadrature) -> [f64; 3] {
    let mut col = [0.0; 3];
    for w in pieces(m, line, s0, s1, &[]).windows(2) {
        if line.height(0.5 * (w[0] + w[1])) > m.top {
            continue;
        }
        walk(line, w[0], w[1], q, |a, b| col = add3(col, panel_column(m, line, a, b)));
    }
    col
}

/// True when the ellipsoid blocks the sun as seen from `x` (a point above
/// the ground).
pub fn in_shadow(x: DVec3, sun: DVec3) -> bool {
    matches!(ray_ellipsoid(x, sun), Some((t0, _)) if t0 > 0.0)
}

/// Transmittance of sunlight from the top of the atmosphere down to `x`,
/// which the caller knows to be sunlit.
pub fn sun_transmittance(m: &Model, x: DVec3, sun: DVec3, q: Quadrature) -> [f64; 3] {
    let line = Line { o: x, d: sun };
    let (_, exit) = line.sphere(bounding_radius(m)).expect("x is inside the atmosphere");
    m.transmittance(column(m, &line, 0.0, exit, q))
}

/// Lowest height of the path from a sunlit `x` to the sun, when that path
/// first descends (the sun is below `x`'s horizon); `None` otherwise.
fn sun_path_lowest_height(m: &Model, x: DVec3, sun: DVec3) -> Option<f64> {
    let line = Line { o: x, d: sun };
    if line.height_and_rate(0.0).1 >= 0.0 || in_shadow(x, sun) {
        return None;
    }
    let (_, exit) = line.sphere(bounding_radius(m))?;
    let t = root(|t| line.height_and_rate(t).1, 0.0, exit, 1e-13);
    Some(line.height(t))
}

/// Where, along [s0, s1] of `line`, the sun's path from the point grazes a
/// kink of the profiles: there the sun's transmittance has a weak
/// singularity, so the integration cuts the ray there too.
fn sun_path_kinks(m: &Model, line: &Line, s0: f64, s1: f64, sun: DVec3) -> Vec<f64> {
    const SAMPLES: usize = 48;
    let lowest = |s: f64| sun_path_lowest_height(m, line.at(s), sun);
    let mut cuts = Vec::new();
    let mut prev: Option<(f64, f64)> = None;
    for i in 0..=SAMPLES {
        let s = s0 + (s1 - s0) * i as f64 / SAMPLES as f64;
        let here = lowest(s).map(|h| (s, h));
        if let (Some((sa, ha)), Some((sb, hb))) = (prev, here) {
            for k in m.kinks() {
                if (ha - k) * (hb - k) < 0.0 {
                    // The lowest height is continuous wherever it exists.
                    cuts.push(root(|s| lowest(s).unwrap_or(ha) - k, sa, sb, 1e-6));
                }
            }
        }
        prev = here;
    }
    cuts
}

/// The part of the line `origin + s * dir` that lies in the planet's
/// shadow: the points from which the ray towards the sun meets the
/// ellipsoid. That set is convex (the ellipsoid swept along the anti-solar
/// direction), so it meets the line in one interval. Exact, from the
/// ellipsoid's quadric xᵀQx = 1 with Q = diag(1/a², 1/a², 1/b²): the ray
/// x + t·l meets it iff B² − A·C ≥ 0 (A = lᵀQl, B = xᵀQl, C = xᵀQx − 1),
/// at positive t iff B < 0 (x outside). Along the line B is linear in s and
/// B² − A·C quadratic.
pub fn shadow_interval(origin: DVec3, dir: DVec3, sun: DVec3) -> Option<(f64, f64)> {
    let w = DVec3::new(1.0 / (WGS84_A * WGS84_A), 1.0 / (WGS84_A * WGS84_A), 1.0 / (WGS84_B * WGS84_B));
    let qd = |u: DVec3, v: DVec3| u.mul_elem(w).dot(v);
    let a = qd(sun, sun);
    let (b0, b1) = (qd(origin, sun), qd(dir, sun));
    let (c0, c1, c2) = (qd(origin, origin) - 1.0, 2.0 * qd(origin, dir), qd(dir, dir));
    // disc(s) = k2 s² + k1 s + k0, with k2 ≤ 0 (Cauchy-Schwarz in Q).
    let (k2, k1, k0) = (b1 * b1 - a * c2, 2.0 * b0 * b1 - a * c1, b0 * b0 - a * c0);
    let (mut lo, mut hi) = if k2 < -1e-12 * a * c2 {
        let d = k1 * k1 - 4.0 * k2 * k0;
        if d < 0.0 {
            return None;
        }
        let qq = -0.5 * (k1 + d.sqrt().copysign(k1));
        let (r1, r2) = (qq / k2, if qq != 0.0 { k0 / qq } else { 0.0 });
        (r1.min(r2), r1.max(r2))
    } else if k0 >= 0.0 {
        // Looking (anti-)parallel to the sun: all or nothing.
        (f64::NEG_INFINITY, f64::INFINITY)
    } else {
        return None;
    };
    // B(s) = b0 + b1 s < 0.
    if b1 > 0.0 {
        hi = hi.min(-b0 / b1);
    } else if b1 < 0.0 {
        lo = lo.max(-b0 / b1);
    } else if b0 >= 0.0 {
        return None;
    }
    (lo < hi).then_some((lo, hi))
}

/// Unit direction, in ECEF, of the ray through the point (px, py) of the
/// image (pixel centres at +0.5), as the pinhole camera defines it.
pub fn pixel_dir(view: &View, px: f64, py: f64) -> DVec3 {
    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height as f64;
    let ndc_x = px / view.width as f64 * 2.0 - 1.0;
    let ndc_y = py / view.height as f64 * 2.0 - 1.0;
    (cam.forward() + cam.right() * (ndc_x * tan_x) - cam.up() * (ndc_y * tan_y)).normalize()
}

/// The reference's answer for one ray.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ray {
    /// Scene-linear radiance with the view's exposure applied.
    pub rgb: [f64; 3],
    /// The ray ends on the ground.
    pub ground: bool,
    /// Lowest height of the ray inside the atmosphere, metres (0 on the
    /// ground).
    pub lowest_height: f64,
    /// Elevation of the sun above the local horizon at that lowest point,
    /// degrees.
    pub lowest_sun_elevation: f64,
    /// Length of the ray inside the atmosphere that lies in the planet's
    /// shadow, metres.
    pub shadowed_length: f64,
    /// Length of the ray inside the atmosphere, metres.
    pub length: f64,
}

/// Single-scattered radiance along the ray `origin + s * dir` (unit `dir`),
/// sun direction `sun` (unit), sun illuminance `sun_e`, no exposure.
pub fn ray_radiance(m: &Model, origin: DVec3, dir: DVec3, sun: DVec3, sun_e: f64, q: Quadrature) -> Ray {
    let line = Line { o: origin, d: dir };
    let mut out = Ray::default();
    let Some((enter, exit)) = line.sphere(bounding_radius(m)) else { return out };
    let ground = match ray_ellipsoid(origin, dir) {
        Some((t0, _)) if t0 > 0.0 => Some(t0),
        _ => None,
    };
    let s0 = enter.max(0.0);
    let s1 = ground.unwrap_or(exit);
    if s1 <= s0 {
        return out;
    }
    out.ground = ground.is_some();
    let mut extra = sun_path_kinks(m, &line, s0, s1, sun);
    if let Some((a, b)) = shadow_interval(origin, dir, sun) {
        extra.extend([a, b]);
    }
    let cuts = pieces(m, &line, s0, s1, &extra);

    let mu = dir.dot(sun);
    let (phase_r, phase_m) = (rayleigh_phase(mu), henyey_greenstein(m.mie_g, mu));
    let mut col = [0.0; 3]; // from the camera to the current panel start
    let mut sum_r = [0.0; 3];
    let mut sum_m = [0.0; 3];
    let mut lowest = (f64::INFINITY, 0.0);
    for w in cuts.windows(2) {
        let (h_mid, _) = line.height_and_rate(0.5 * (w[0] + w[1]));
        if h_mid > m.top {
            continue;
        }
        for s in [w[0], w[1]] {
            let h = line.height(s);
            if h < lowest.0 {
                lowest = (h, s);
            }
        }
        out.length += w[1] - w[0];
        let lit = !in_shadow(line.at(0.5 * (w[0] + w[1])), sun);
        if !lit {
            out.shadowed_length += w[1] - w[0];
        }
        walk(&line, w[0], w[1], q, |a, b| {
            if lit {
                let (c, half) = (0.5 * (a + b), 0.5 * (b - a));
                for i in 0..4 {
                    let s = c + half * GL4_X[i];
                    let x = line.at(s);
                    let rho = m.density(ecef_to_geodetic(x).height);
                    let view_t = m.transmittance(add3(col, panel_column(m, &line, a, s)));
                    let sun_t = sun_transmittance(m, x, sun, q);
                    for k in 0..3 {
                        let t = GL4_W[i] * half * view_t[k] * sun_t[k];
                        sum_r[k] += t * rho[0];
                        sum_m[k] += t * rho[1];
                    }
                }
            }
            col = add3(col, panel_column(m, &line, a, b));
        });
    }
    let mut rgb = [0, 1, 2].map(|k| sun_e * (m.rayleigh_scattering[k] * phase_r * sum_r[k] + m.mie_scattering * phase_m * sum_m[k]));

    if let Some(t) = ground {
        let x = line.at(t);
        let g = ecef_to_geodetic(x);
        let cos_sun = surface_normal(g.lat, g.lon).dot(sun);
        if cos_sun > 0.0 {
            let sun_t = sun_transmittance(m, x, sun, q);
            let view_t = m.transmittance(col);
            for k in 0..3 {
                rgb[k] += m.ground_albedo[k] * sun_e / PI * cos_sun * sun_t[k] * view_t[k];
            }
        }
        lowest = (0.0, t);
    }
    if lowest.0.is_finite() {
        let g = ecef_to_geodetic(line.at(lowest.1));
        out.lowest_height = lowest.0.max(0.0);
        out.lowest_sun_elevation = surface_normal(g.lat, g.lon).dot(sun).clamp(-1.0, 1.0).asin().to_degrees();
    }
    out.rgb = rgb;
    out
}

/// The reference radiance of the pixel centre (x + 0.5, y + 0.5), exposure
/// applied, as the engine's linear output would hold it.
pub fn pixel(m: &Model, view: &View, x: u32, y: u32, q: Quadrature) -> Ray {
    let dir = pixel_dir(view, x as f64 + 0.5, y as f64 + 0.5);
    let mut r = ray_radiance(m, view.camera.pos, dir, view.sun_dir.normalize(), view.sun_illuminance as f64, q);
    r.rgb = r.rgb.map(|v| v * view.exposure as f64);
    r
}

/// [`pixel`] for many pixels, spread over the machine's cores.
pub fn pixels(m: &Model, view: &View, at: &[(u32, u32)], q: Quadrature) -> Vec<Ray> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut out = vec![Ray::default(); at.len()];
    let chunk = at.len().div_ceil(threads * 4).max(1);
    let work = std::sync::Mutex::new(at.chunks(chunk).zip(out.chunks_mut(chunk)));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let next = work.lock().unwrap().next();
                    let Some((at, out)) = next else { break };
                    for (&(x, y), r) in at.iter().zip(out) {
                        *r = pixel(m, view, x, y, q);
                    }
                }
            });
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_geo::{Geodetic, geodetic_to_ecef};

    fn lcg(seed: &mut u64) -> f64 {
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (*seed >> 11) as f64 / (1u64 << 53) as f64
    }
    fn direction(seed: &mut u64) -> DVec3 {
        let z = lcg(seed) * 2.0 - 1.0;
        let a = lcg(seed) * core::f64::consts::TAU;
        let r = (1.0 - z * z).sqrt();
        DVec3::new(r * a.cos(), r * a.sin(), z)
    }

    #[test]
    fn shadow_interval_agrees_with_ray_ellipsoid_point_by_point() {
        let mut seed = 7;
        let mut checked = 0;
        let mut inside = 0;
        for _ in 0..400 {
            let sun = direction(&mut seed);
            let g = ecef_to_geodetic(direction(&mut seed) * WGS84_A);
            let origin = geodetic_to_ecef(Geodetic { height: 2.0 + 2.0e5 * lcg(&mut seed), ..g });
            let dir = direction(&mut seed);
            let iv = shadow_interval(origin, dir, sun);
            for k in 0..200 {
                let s = k as f64 * 2_000.0;
                let x = origin + dir * s;
                if ecef_to_geodetic(x).height < 1.0 {
                    break;
                }
                let predicted = iv.is_some_and(|(a, b)| s > a && s < b);
                let near_edge = iv.is_some_and(|(a, b)| (s - a).abs() < 1e-3 || (s - b).abs() < 1e-3);
                if !near_edge {
                    assert_eq!(predicted, in_shadow(x, sun), "origin {origin:?} dir {dir:?} sun {sun:?} s {s}");
                    checked += 1;
                    inside += predicted as u32;
                }
            }
        }
        assert!(checked > 10_000 && inside > 1_000, "checked {checked}, in shadow {inside}");
    }

    #[test]
    fn earth_follows_the_cited_formulas() {
        // Bruneton 2017: Rayleigh scattering 1.24062e-6 / λ⁴ per metre (λ in
        // µm) at 680, 550 and 440 nm; Mie extinction 5.328e-3 over a scale
        // height of 1200 m, with single scattering albedo 0.9.
        for (beta, lambda) in EARTH.rayleigh_scattering.iter().zip([0.680f64, 0.550, 0.440]) {
            assert!((beta / (1.24062e-6 / lambda.powi(4)) - 1.0).abs() < 1e-3, "Rayleigh at {lambda} um: {beta}");
        }
        assert!((EARTH.mie_extinction / (5.328e-3 / EARTH.mie_scale_height) - 1.0).abs() < 1e-9);
        assert!((EARTH.mie_scattering / (0.9 * EARTH.mie_extinction) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn ozone_follows_the_cited_cross_sections() {
        // As in the implementation published with Bruneton 2017 (its demo): a
        // column of 300 Dobson units of 2.687e20 molecules/m², and the
        // absorption cross sections of ozone in m² at 680, 550 and 440 nm,
        // 10 nm averages of the University of Bremen's spectra for 233 K. A
        // tent of half width w that peaks at 1 holds as much as a layer of
        // thickness w at full density.
        let column = 300.0 * 2.687e20;
        let density = column / EARTH.ozone_half_width;
        for ((beta, nm), cross_section) in EARTH.ozone_absorption.iter().zip([680, 550, 440]).zip([1.209e-25, 3.5e-25, 1.582e-26]) {
            let expected = density * cross_section;
            let off = beta / expected - 1.0;
            assert!(
                off.abs() < 2e-3,
                "ozone at {nm} nm absorbs {beta:e} per metre, the cross section gives {expected:.4e} ({:+.2}%)",
                off * 100.0
            );
        }
    }

    #[test]
    fn earth_has_the_cited_profiles() {
        // Bruneton 2017 and Hillaire 2020: scale heights of 8000 m (Rayleigh)
        // and 1200 m (Mie), a haze with an asymmetry of 0.8. Bruneton gives
        // the ozone layer as two lines, h / 15 km - 2/3 below 25 km and
        // 8/3 - h / 15 km above, cut off at zero. Hillaire's atmosphere ends
        // 100 km up.
        for km in 0..=100 {
            let h = f64::from(km) * 1000.0;
            let ozone = if km < 25 { h / 15_000.0 - 2.0 / 3.0 } else { 8.0 / 3.0 - h / 15_000.0 };
            let cited = [(-h / 8_000.0).exp(), (-h / 1_200.0).exp(), ozone.max(0.0)];
            let found = EARTH.density(h);
            for (k, name) in ["Rayleigh", "Mie", "ozone"].into_iter().enumerate() {
                assert!((found[k] - cited[k]).abs() < 1e-12, "{name} density at {km} km is {:.6}, cited {:.6}", found[k], cited[k]);
            }
        }
        assert_eq!(EARTH.density(100_001.0), [0.0; 3], "there is air above 100 km");
        assert_eq!(EARTH.mie_g, 0.8, "asymmetry of the haze");
    }

    #[test]
    fn phase_functions_are_normalised_and_point_forward() {
        // Scattering only redistributes light: a phase function integrates to
        // 1 over the sphere. The mean cosine of Henyey-Greenstein is g.
        let n = 200_000;
        let (mut rayleigh, mut mie, mut mean_mu) = (0.0, 0.0, 0.0);
        for i in 0..n {
            let mu = -1.0 + (i as f64 + 0.5) * 2.0 / n as f64;
            let ring = 2.0 * PI * 2.0 / n as f64;
            rayleigh += rayleigh_phase(mu) * ring;
            mie += henyey_greenstein(EARTH.mie_g, mu) * ring;
            mean_mu += henyey_greenstein(EARTH.mie_g, mu) * ring * mu;
        }
        assert!((rayleigh - 1.0).abs() < 1e-8 && (mie - 1.0).abs() < 1e-8, "{rayleigh} {mie}");
        assert!((mean_mu - EARTH.mie_g).abs() < 1e-8, "{mean_mu}");
    }

    #[test]
    fn vertical_column_matches_closed_form() {
        // Straight up from the ground at several latitudes: columns equal the
        // closed-form integrals of the profiles.
        for lat in [0.0, 30.0, 60.0, 89.0] {
            let g = Geodetic::from_degrees(lat, 10.0, 0.0);
            let up = surface_normal(g.lat, g.lon);
            let line = Line { o: geodetic_to_ecef(g), d: up };
            let col = column(&EARTH, &line, 0.0, 150_000.0, Quadrature::DEFAULT);
            let exact = EARTH.vertical_column();
            for k in 0..3 {
                assert!((col[k] / exact[k] - 1.0).abs() < 1e-9, "lat {lat} species {k}: {} vs {}", col[k], exact[k]);
            }
        }
    }
}
