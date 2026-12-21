//! Independent CPU reference for the globe, in `f64`, in real ECEF space.
//!
//! It deliberately shares no code with the shader path: the shader works in
//! scaled "unit space" from packed `f32` push constants; this works on the
//! ellipsoid itself through `atlas_geo`. Agreement between the two is the
//! evidence that the GPU image is geometrically right.

use atlas_frame::View;
use atlas_geo::{WGS84_A, ecef_to_geodetic, ray_ellipsoid, surface_normal};
use atlas_globe::{ALBEDO, GRATICULE_COLOR, GRATICULE_MAX_LAT_DEG, GRATICULE_OPACITY, GRATICULE_STEP_DEG};
use atlas_math::DVec3;

#[derive(Clone, Copy, Debug, Default)]
pub struct RefPixel {
    /// The pixel-centre ray hits the ellipsoid in front of the camera.
    pub hit: bool,
    /// Expected scene-linear colour (atmosphere off).
    pub rgb: [f64; 3],
    /// Graticule coverage in [0, 1] (0 when the graticule is off).
    pub line: f64,
    /// Geodetic latitude/longitude of the hit point, radians.
    pub lat: f64,
    pub lon: f64,
    /// Distance from the camera to the hit point, metres.
    pub t: f64,
    /// Cosine between the surface normal and the sun.
    pub n_dot_l: f64,
}

pub struct Reference {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<RefPixel>,
}

impl Reference {
    #[inline]
    pub fn at(&self, x: u32, y: u32) -> &RefPixel {
        &self.pixels[(y * self.width + x) as usize]
    }

    /// True when `hit` differs anywhere in the (2r+1)² neighbourhood: such
    /// pixels straddle the silhouette and are judged leniently.
    pub fn on_silhouette(&self, x: u32, y: u32, r: i32) -> bool {
        let here = self.at(x, y).hit;
        for dy in -r..=r {
            for dx in -r..=r {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= self.width as i32 || ny >= self.height as i32 {
                    continue;
                }
                if self.at(nx as u32, ny as u32).hit != here {
                    return true;
                }
            }
        }
        false
    }

    pub fn hit_count(&self) -> usize {
        self.pixels.iter().filter(|p| p.hit).count()
    }
}

/// Direction of the ray through the centre of pixel (x, y), not normalised
/// (forward component 1), in ECEF.
pub fn pixel_ray(view: &View, x: u32, y: u32) -> DVec3 {
    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height as f64;
    let ndc_x = (x as f64 + 0.5) / view.width as f64 * 2.0 - 1.0;
    let ndc_y = (y as f64 + 0.5) / view.height as f64 * 2.0 - 1.0;
    cam.forward() + cam.right() * (ndc_x * tan_x) - cam.up() * (ndc_y * tan_y)
}

/// Renders the globe (no atmosphere) on the CPU.
pub fn render(view: &View, graticule: bool) -> Reference {
    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let pixel_angle = 2.0 * tan_y / view.height as f64;
    let mut pixels = Vec::with_capacity((view.width * view.height) as usize);
    for y in 0..view.height {
        for x in 0..view.width {
            let ray = pixel_ray(view, x, y);
            let ray_len = ray.length();
            let dir = ray * (1.0 / ray_len);
            let mut px = RefPixel::default();
            let hit = ray_ellipsoid(cam.pos, dir).map(|(t_near, _)| t_near).filter(|&t_near| t_near > 0.0);
            if let Some(t_near) = hit {
                let p = cam.pos + dir * t_near;
                let g = ecef_to_geodetic(p);
                let n = surface_normal(g.lat, g.lon);
                let n_dot_l = n.dot(view.sun_dir).max(0.0);
                let mut albedo = ALBEDO;
                if graticule {
                    let step = GRATICULE_STEP_DEG.to_radians();
                    let d_lat = (g.lat - (g.lat / step).round() * step).abs();
                    let d_lon = (g.lon - (g.lon / step).round() * step).abs() * g.lat.cos();
                    let dist = if g.lat.abs() < GRATICULE_MAX_LAT_DEG.to_radians() { d_lat.min(d_lon) } else { d_lat };
                    let cos_i = (-dir.dot(n)).max(0.05);
                    let w = (t_near / WGS84_A * pixel_angle / (ray_len * cos_i)).max(1e-9);
                    px.line = (1.5 - dist / w).clamp(0.0, 1.0);
                    for c in 0..3 {
                        albedo[c] += (GRATICULE_COLOR[c] - albedo[c]) * px.line * GRATICULE_OPACITY;
                    }
                }
                let k = view.sun_illuminance as f64 / core::f64::consts::PI * n_dot_l * view.exposure as f64;
                px.hit = true;
                px.rgb = [albedo[0] * k, albedo[1] * k, albedo[2] * k];
                px.lat = g.lat;
                px.lon = g.lon;
                px.t = t_near;
                px.n_dot_l = n_dot_l;
            }
            pixels.push(px);
        }
    }
    Reference { width: view.width, height: view.height, pixels }
}

/// Narkowicz ACES fit (must match `tonemap_aces` in globe.frag).
pub fn tonemap_aces(x: f64) -> f64 {
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}

/// IEC 61966-2-1 sRGB encoding.
pub fn srgb_oetf(x: f64) -> f64 {
    if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}

/// SMPTE ST 2084 (PQ) encoding of luminance / 10 000 cd/m².
pub fn pq_oetf(y: f64) -> f64 {
    let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
    let (c1, c2, c3) = (3424.0 / 4096.0, 2413.0 / 4096.0 * 32.0, 2392.0 / 4096.0 * 32.0);
    let p = y.clamp(0.0, 1.0).powf(m1);
    ((c1 + c2 * p) / (1.0 + c3 * p)).powf(m2)
}

/// BT.709 to BT.2020 primaries (ITU-R BT.2087).
pub fn bt709_to_bt2020(c: [f64; 3]) -> [f64; 3] {
    [
        0.6274 * c[0] + 0.3293 * c[1] + 0.0433 * c[2],
        0.0691 * c[0] + 0.9195 * c[1] + 0.0114 * c[2],
        0.0164 * c[0] + 0.0880 * c[1] + 0.8956 * c[2],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_functions_hit_published_points() {
        // sRGB: mid grey 0.2140 linear <-> 0.5 encoded; continuity at the knee.
        assert!((srgb_oetf(0.214_041_14) - 0.5).abs() < 1e-6);
        assert!((srgb_oetf(0.003_130_8) - 12.92 * 0.003_130_8).abs() < 1e-7);
        assert_eq!(srgb_oetf(0.0), 0.0);
        assert!((srgb_oetf(1.0) - 1.0).abs() < 1e-12);
        // PQ: 100 cd/m² -> 0.5081, 10 000 -> 1, 0 -> ~0 (c1^m2 offset is tiny).
        assert!((pq_oetf(0.01) - 0.508_078).abs() < 1e-5, "{}", pq_oetf(0.01));
        assert!((pq_oetf(1.0) - 1.0).abs() < 1e-12);
        assert!(pq_oetf(0.0) < 1e-6);
        // White stays white across the primaries conversion (rows sum to 1).
        let w = bt709_to_bt2020([1.0, 1.0, 1.0]);
        assert!(w.iter().all(|v| (v - 1.0).abs() < 1e-3));
    }
}
