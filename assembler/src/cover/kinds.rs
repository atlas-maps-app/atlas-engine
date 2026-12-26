//! Which class of ground has what is said in OpenStreetMap: one table, and what it does not hold for.
//!
//! Where it is not plain, a thing gets the class that ESA's WorldCover has for ground that looks like it, so that a map made of either means
//! the same by its colours.

use atlas_geo::cover::{BARE, BUILT, CROPS, GRASS, ICE, MANGROVES, SHRUBS, TREES, WATER, WETLAND};

/// Key, value, class.
type Kind = (&'static str, &'static str, u8);

/// The first line that fits counts. So what is there (`natural`) comes before what it is used for. Lines with the same key stand together.
///
/// Not in it, for these say nothing about the ground: whose it is and what is allowed there (`boundary`, `leisure=nature_reserve`,
/// `landuse=military`), what it is in winter (`landuse=winter_sports`), and `natural=coastline`, which is a line with the sea on one side.
/// Nor what is mostly a line even if it comes back to its beginning: `natural=cliff`, `leisure=track`, `aeroway=runway`, all roads.
/// Nor buildings: they stand on ground that has a kind, and the few that do not are 0.2 % of Switzerland for as many corners as all the rest.
const KINDS: &[Kind] = &[
    // (These two stand beside `natural=wetland`.) A wood that stands in water is a wood from above.
    ("wetland", "mangrove", MANGROVES),
    ("wetland", "swamp", TREES),
    ("natural", "water", WATER),
    ("natural", "glacier", ICE),
    // Rock, what has come down from it, and sand are one class.
    ("natural", "bare_rock", BARE),
    ("natural", "rock", BARE),
    ("natural", "stone", BARE),
    ("natural", "scree", BARE),
    ("natural", "shingle", BARE),
    ("natural", "gravel", BARE),
    ("natural", "landslide", BARE),
    ("natural", "sand", BARE),
    ("natural", "beach", BARE),
    ("natural", "dune", BARE),
    ("natural", "mud", BARE),
    ("natural", "wood", TREES),
    ("natural", "scrub", SHRUBS),
    ("natural", "shrubbery", SHRUBS),
    // Heather and dwarf shrubs. In the Alps that is what is above the last trees.
    ("natural", "heath", SHRUBS),
    ("natural", "moor", SHRUBS),
    ("natural", "grassland", GRASS),
    // Open ground above the trees. It says where that is more than what grows there: some of it is heath or rock, but nothing says which.
    ("natural", "fell", GRASS),
    ("natural", "tundra", GRASS),
    ("natural", "wetland", WETLAND),
    ("landuse", "forest", TREES),
    // Rows of trees are trees, and vines are as high as shrubs.
    ("landuse", "orchard", TREES),
    ("landuse", "vineyard", SHRUBS),
    ("landuse", "plant_nursery", SHRUBS),
    ("landuse", "meadow", GRASS),
    ("landuse", "grass", GRASS),
    ("landuse", "village_green", GRASS),
    ("landuse", "recreation_ground", GRASS),
    // Where something will be built, and nothing is yet.
    ("landuse", "greenfield", GRASS),
    ("landuse", "cemetery", GRASS),
    ("landuse", "farmland", CROPS),
    ("landuse", "allotments", CROPS),
    ("landuse", "residential", BUILT),
    ("landuse", "commercial", BUILT),
    ("landuse", "industrial", BUILT),
    ("landuse", "retail", BUILT),
    ("landuse", "education", BUILT),
    ("landuse", "religious", BUILT),
    ("landuse", "garages", BUILT),
    ("landuse", "depot", BUILT),
    ("landuse", "railway", BUILT),
    ("landuse", "farmyard", BUILT),
    ("landuse", "greenhouse_horticulture", BUILT),
    // Where something is being built, or was.
    ("landuse", "construction", BUILT),
    ("landuse", "brownfield", BUILT),
    ("landuse", "quarry", BARE),
    ("landuse", "landfill", BARE),
    ("landuse", "reservoir", WATER),
    ("landuse", "basin", WATER),
    // What rivers were called before they became `natural=water`.
    ("waterway", "riverbank", WATER),
    ("waterway", "dock", WATER),
    ("leisure", "park", GRASS),
    ("leisure", "garden", GRASS),
    ("leisure", "golf_course", GRASS),
    ("leisure", "pitch", GRASS),
    ("leisure", "playground", GRASS),
    ("leisure", "sports_centre", BUILT),
    ("leisure", "stadium", BUILT),
    ("tourism", "camp_site", GRASS),
    ("tourism", "caravan_site", GRASS),
    ("amenity", "grave_yard", GRASS),
    // The ground around such houses: roofs, yards and paths, as in a town.
    ("amenity", "parking", BUILT),
    ("amenity", "school", BUILT),
    ("amenity", "kindergarten", BUILT),
    ("amenity", "college", BUILT),
    ("amenity", "university", BUILT),
    ("amenity", "hospital", BUILT),
    ("amenity", "social_facility", BUILT),
    ("amenity", "prison", BUILT),
    // Most of an airfield is grass, whatever its name says.
    ("aeroway", "aerodrome", GRASS),
    ("aeroway", "apron", BUILT),
    ("aeroway", "helipad", BUILT),
    ("power", "substation", BUILT),
    ("man_made", "wastewater_plant", BUILT),
];

/// The class of an area with these tags, if they say one.
pub fn class<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> Option<u8> {
    // Under the ground, or under a roof. And a way that comes back to its beginning may be a line nevertheless, if it says so.
    let is_hidden = ["tunnel", "covered"].iter().any(|key| tag(key).is_some_and(|value| value != "no"))
        || ["location", "parking"].iter().any(|key| tag(key) == Some("underground"));
    let is_line = tag("area") == Some("no");
    if is_hidden || is_line {
        return None;
    }
    // A basin like that has water for some days after rain, and nothing says what is there in between.
    let is_dry = ["detention", "infiltration"].iter().any(|kind| tag("basin") == Some(kind));
    KINDS.chunk_by(|a, b| a.0 == b.0).find_map(|lines| {
        let value = tag(lines[0].0)?;
        lines.iter().find(|line| line.1 == value && !(is_dry && value == "basin")).map(|line| line.2)
    })
}

/// Water and ice are over everything else: a wood that is drawn into a lake does not dry it up.
pub fn is_over_others(class: u8) -> bool {
    matches!(class, WATER | ICE)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line that stands behind another one with its key and value would never count, nor would one whose key is torn apart from its others
    /// be where the table says.
    #[test]
    fn every_line_counts() {
        let keys: Vec<&str> = KINDS.chunk_by(|a, b| a.0 == b.0).map(|lines| lines[0].0).collect();
        assert!((1..keys.len()).all(|i| !keys[..i].contains(&keys[i])), "{keys:?}");
        for (key, value, of) in KINDS {
            assert_eq!(class(|asked| (asked == *key).then_some(*value)), Some(*of), "{key}={value}");
        }
    }
}
