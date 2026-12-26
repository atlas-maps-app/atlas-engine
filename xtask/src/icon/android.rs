//! The icon as Android wants it: three layers out of shapes, and one file that says which layer is which ("adaptive icon"). Android
//! draws them itself, in every size, so there are no pixels in the package.
//!
//! They are written as text here, and `aapt2` makes of that what Android reads. `layer` reads that back, as `aapt2` prints it.

use super::{Drawing, Line, Shape};
use std::collections::BTreeMap;

/// The layers by their names, from the bottom to the top, and last the one that takes the colour of the wallpaper.
pub const LAYERS: [&str; 3] = ["res/drawable/background.xml", "res/drawable/foreground.xml", "res/drawable/one_colour.xml"];
/// Which layer is which.
pub const ICON: &str = "res/mipmap-anydpi-v26/icon.xml";
/// The list of all that has a number, by which the manifest names the icon.
pub const LIST: &str = "resources.arsc";

/// All that the icon takes in the package.
pub fn files() -> impl Iterator<Item = &'static str> {
    std::iter::once(ICON).chain(LAYERS).chain([LIST])
}

const WORDS: &str = "xmlns:android=\"http://schemas.android.com/apk/res/android\"";

/// What `aapt2` makes the files of these names of.
pub fn sources(drawing: &Drawing) -> Vec<(String, String)> {
    let named = |(element, name): (&str, &str)| format!("  <{element} android:drawable=\"@drawable/{name}\"/>\n");
    let which: String = [("background", "background"), ("foreground", "foreground"), ("monochrome", "one_colour")].map(named).concat();
    let icon = (ICON.to_string(), format!("<adaptive-icon {WORDS}>\n{which}</adaptive-icon>\n"));
    let layers = LAYERS.iter().zip(drawing.layers()).map(|(name, shapes)| (name.to_string(), vector(shapes)));
    layers.chain([icon]).collect()
}

fn vector(shapes: &[Shape]) -> String {
    let path = |Shape { path, colour, line }: &Shape| {
        let what = match line {
            None => format!("fillColor=\"#{colour:08x}\""),
            Some(Line { width, is_round }) => {
                let end = if *is_round { "round" } else { "butt" };
                let line = format!("strokeWidth=\"{width}\" android:strokeLineCap=\"{end}\" android:strokeLineJoin=\"round\"");
                format!("strokeColor=\"#{colour:08x}\" android:{line}")
            }
        };
        format!("  <path android:{what} android:pathData=\"{path}\"/>\n")
    };
    let size = "android:width=\"108dp\" android:height=\"108dp\" android:viewportWidth=\"108\" android:viewportHeight=\"108\"";
    format!("<vector {WORDS} {size}>\n{}</vector>\n", shapes.iter().map(path).collect::<String>())
}

/// The shapes of a layer, out of what `aapt2 dump xmltree` prints of it. Whatever is not as `vector` writes it is an error.
pub fn layer(tree: &str) -> Result<Vec<Shape>, String> {
    // Each element with what is said of it: `A: http://schemas.android.com/apk/res/android:width(0x01010159)=108.000000dp`
    let mut elements: Vec<(&str, BTreeMap<&str, &str>)> = Vec::new();
    for line in tree.lines().map(str::trim) {
        if let Some(element) = line.strip_prefix("E: ") {
            elements.push((element.split(" (line=").next().unwrap_or_default(), BTreeMap::new()));
        } else if let (Some(said), Some((_, about))) = (line.strip_prefix("A: "), elements.last_mut()) {
            let (name, value) = said.split_once('=').ok_or(said)?;
            let name = name.rsplit(':').next().and_then(|name| name.split('(').next()).unwrap_or_default();
            // (What is text is there twice, the second time as it was written.)
            about.insert(name, value.split(" (Raw: ").next().unwrap_or_default().trim_matches('"'));
        }
    }
    let size = [("height", "108.000000dp"), ("viewportHeight", "108"), ("viewportWidth", "108"), ("width", "108.000000dp")];
    match elements.split_first() {
        Some((("vector", about), paths)) if about.iter().map(|(name, value)| (*name, *value)).eq(size) => {
            paths.iter().map(|(element, about)| if *element == "path" { shape(about) } else { Err(format!("a {element}")) }).collect()
        }
        first => Err(format!("{first:?} is no drawing of 108 x 108")),
    }
}

fn shape(about: &BTreeMap<&str, &str>) -> Result<Shape, String> {
    let wrong = || format!("{about:?} is no shape");
    let text = |name: &str| about.get(name).copied().ok_or_else(wrong);
    let is_area = about.contains_key("fillColor");
    let colour = text(if is_area { "fillColor" } else { "strokeColor" })?.strip_prefix('#').filter(|digits| digits.len() == 8);
    let colour = colour.and_then(|digits| u32::from_str_radix(digits, 16).ok()).ok_or_else(wrong)?;
    // (0 is a line that ends where it ends, 1 one with half a circle there. And 1 is a round corner.)
    let line = match (is_area, about.get("strokeLineCap"), about.get("strokeLineJoin")) {
        (true, None, None) => None,
        (false, Some(end @ (&"0" | &"1")), Some(&"1")) => {
            Some(Line { width: text("strokeWidth")?.parse().map_err(|_| wrong())?, is_round: *end == "1" })
        }
        _ => return Err(wrong()),
    };
    // Nothing else is said of it.
    let known = if is_area { 2 } else { 5 };
    if about.len() == known { Ok(Shape { path: text("pathData")?.to_string(), colour, line }) } else { Err(wrong()) }
}
