//! The plane that touches the ellipsoid in one place: what is near it is counted from there in
//! metres, to the east, to the north and up.

use crate::cube::Tile;
use crate::{WGS84_A, WGS84_B, ecef_to_geodetic, enu_basis, ray_ellipsoid};
use atlas_math::DVec3;

/// Such a plane. East, north and up are the axes `x`, `y` and `z`: seen from above, what goes round
/// against the clock on the globe does so here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    /// Where it touches, in metres (ECEF).
    pub origin: DVec3,
    pub east: DVec3,
    pub north: DVec3,
    pub up: DVec3,
}

impl Plane {
    /// The one that touches in the middle of a tile.
    pub fn of(tile: Tile) -> Self {
        let origin = tile.at(0.5, 0.5).mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
        let g = ecef_to_geodetic(origin);
        let (east, north, up) = enu_basis(g.lat, g.lon);
        Self { origin, east, north, up }
    }

    /// From metres of the whole Earth (ECEF).
    pub fn from_world(&self, p: DVec3) -> DVec3 {
        let p = p - self.origin;
        DVec3::new(p.dot(self.east), p.dot(self.north), p.dot(self.up))
    }

    /// The inverse of [`Self::from_world`].
    pub fn to_world(&self, p: DVec3) -> DVec3 {
        self.origin + self.east * p.x + self.north * p.y + self.up * p.z
    }

    /// How high above the plane the ellipsoid's surface is: below 0 everywhere but where they
    /// touch. Nothing if there is none below: that is more than a quarter of the Earth away.
    pub fn ground(&self, east: f64, north: f64) -> Option<f64> {
        let (_, far) = ray_ellipsoid(self.to_world(DVec3::new(east, north, 0.0)), self.up)?;
        Some(far)
    }
}
