//! The icon as Android wants it: three layers out of shapes, and one file that says which layer is which ("adaptive icon"). Android
//! draws them itself, in every size, so there are no pixels in the package.
//!
//! They are written as text here, and `aapt2` makes of that what Android reads. Of each paint that goes from one colour to another it
//! makes a file of its own, which has a number, too. `layer` reads all that back, as `aapt2` prints it.

use super::{Drawing, Line, Paint, Shape, Stop};
use std::collections::BTreeMap;

/// The layers by their names, from the bottom to the top, and last the one that takes the colour of the wallpaper.
pub const LAYERS: [&str; 3] = ["res/drawable/background.xml", "res/drawable/foreground.xml", "res/drawable/one_colour.xml"];
/// Which layer is which.
pub const ICON: &str = "res/mipmap-anydpi-v26/icon.xml";
/// The list of all that has a number, by which the manifest names the icon.
pub const LIST: &str = "resources.arsc";

/// All that this drawing takes in the package.
pub fn files(drawing: &Drawing) -> Vec<String> {
    let is_flat = |shape: &&Shape| matches!(shape.paint, Paint::Flat(_));
    let paints = LAYERS.iter().zip(drawing.layers()).flat_map(|(file, shapes)| {
        // (The names are those that `aapt2` gives them.)
        let name = file.trim_start_matches("res/drawable/").trim_end_matches(".xml");
        (0..shapes.iter().filter(|shape| !is_flat(shape)).count()).map(move |i| format!("res/drawable/${name}__{i}.xml"))
    });
    let named = [ICON].into_iter().chain(LAYERS).map(String::from);
    named.chain(paints).chain([LIST.to_string()]).collect()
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
    let path = |Shape { path, paint, line }: &Shape| {
        let (what, line) = match line {
            None => ("fillColor", String::new()),
            Some(Line { width, is_round }) => {
                let end = if *is_round { "round" } else { "butt" };
                let line = format!("android:strokeWidth=\"{width}\" android:strokeLineCap=\"{end}\" android:strokeLineJoin=\"round\" ");
                ("strokeColor", line)
            }
        };
        let colours = |stops: &[Stop]| {
            let item = |(at, colour): &Stop| format!("        <item android:offset=\"{at}\" android:color=\"#{colour:08x}\"/>\n");
            stops.iter().map(item).collect::<String>()
        };
        let (kind, stops) = match paint {
            Paint::Flat(colour) => return format!("  <path android:{what}=\"#{colour:08x}\" {line}android:pathData=\"{path}\"/>\n"),
            Paint::Linear([[ax, ay], [bx, by]], stops) => {
                let way = format!("android:startX=\"{ax}\" android:startY=\"{ay}\" android:endX=\"{bx}\" android:endY=\"{by}\"");
                (format!("linear\" {way}"), stops)
            }
            Paint::Radial([x, y], radius, stops) => {
                (format!("radial\" android:centerX=\"{x}\" android:centerY=\"{y}\" android:gradientRadius=\"{radius}\""), stops)
            }
        };
        let paint = format!("      <gradient android:type=\"{kind}>\n{}      </gradient>\n", colours(stops));
        let paint = format!("    <aapt:attr name=\"android:{what}\">\n{paint}    </aapt:attr>\n");
        format!("  <path {line}android:pathData=\"{path}\">\n{paint}  </path>\n")
    };
    let size = "android:width=\"108dp\" android:height=\"108dp\" android:viewportWidth=\"108\" android:viewportHeight=\"108\"";
    let words = format!("{WORDS} xmlns:aapt=\"http://schemas.android.com/aapt\"");
    format!("<vector {words} {size}>\n{}</vector>\n", shapes.iter().map(path).collect::<String>())
}

/// What is said of an element.
type About<'a> = BTreeMap<&'a str, &'a str>;

/// The elements of a file with what is said of each, out of what `aapt2 dump xmltree` prints of it:
/// `A: http://schemas.android.com/apk/res/android:width(0x01010159)=108.000000dp`
fn elements(tree: &str) -> Result<Vec<(&str, About<'_>)>, String> {
    let mut elements: Vec<(&str, About)> = Vec::new();
    for line in tree.lines().map(str::trim) {
        if let Some(element) = line.strip_prefix("E: ") {
            elements.push((element.split(" (line=").next().unwrap_or_default(), About::new()));
        } else if let (Some(said), Some((_, about))) = (line.strip_prefix("A: "), elements.last_mut()) {
            let (name, value) = said.split_once('=').ok_or(said)?;
            let name = name.rsplit(':').next().and_then(|name| name.split('(').next()).unwrap_or_default();
            // (What is text is there twice, the second time as it was written.)
            about.insert(name, value.split(" (Raw: ").next().unwrap_or_default().trim_matches('"'));
        }
    }
    Ok(elements)
}

/// The shapes of a layer, out of what `aapt2 dump xmltree` prints of it and `aapt2 dump resources` of the package. `dump` does the
/// former for a file of its own. Whatever is not as `vector` writes it is an error.
pub fn layer(file: &str, list: &str, dump: &dyn Fn(&str) -> Result<String, String>) -> Result<Vec<Shape>, String> {
    let size = [("height", "108.000000dp"), ("viewportHeight", "108"), ("viewportWidth", "108"), ("width", "108.000000dp")];
    let tree = dump(file)?;
    let elements = elements(&tree)?;
    match elements.split_first() {
        Some((("vector", about), paths)) if about.iter().map(|(name, value)| (*name, *value)).eq(size) => {
            let shape = |(element, about): &(&str, About)| {
                if *element == "path" { shape(about, list, dump) } else { Err(format!("{file}: a {element}")) }
            };
            paths.iter().map(shape).collect()
        }
        first => Err(format!("{file}: {first:?} is no drawing of 108 x 108")),
    }
}

/// One thing that is said of an element, and what is wrong if it is not said.
fn text<'a>(about: &About<'a>, name: &str) -> Result<&'a str, String> {
    about.get(name).copied().ok_or_else(|| format!("{about:?} says no {name}"))
}

fn number(about: &About, name: &str) -> Result<f64, String> {
    let said = text(about, name)?;
    // (It has them as numbers of 32 bits. The nearest one of few digits is the one that was written.)
    let written = said.parse::<f32>().ok().and_then(|number| number.to_string().parse().ok());
    written.ok_or_else(|| format!("{name} is {said}, and no number"))
}

fn colour(about: &About, name: &str) -> Result<u32, String> {
    let said = text(about, name)?;
    let digits = said.strip_prefix('#').filter(|digits| digits.len() == 8);
    digits.and_then(|digits| u32::from_str_radix(digits, 16).ok()).ok_or_else(|| format!("{name} is {said}, and no colour"))
}

fn shape(about: &About, list: &str, dump: &dyn Fn(&str) -> Result<String, String>) -> Result<Shape, String> {
    let path = text(about, "pathData")?.to_string();
    let is_area = about.contains_key("fillColor");
    let what = if is_area { "fillColor" } else { "strokeColor" };
    let paint = match text(about, what)?.strip_prefix("@0x") {
        None => Paint::Flat(colour(about, what)?),
        Some(id) => paint(&dump(place(id, list)?)?)?,
    };
    // (0 is a line that ends where it ends, 1 one with half a circle there. And 1 is a round corner.)
    let line = match (is_area, about.get("strokeLineCap"), about.get("strokeLineJoin")) {
        (true, None, None) => None,
        (false, Some(end @ (&"0" | &"1")), Some(&"1")) => Some(Line { width: number(about, "strokeWidth")?, is_round: *end == "1" }),
        _ => return Err(format!("{about:?} is no line")),
    };
    // Nothing else is said of it.
    if about.len() == if is_area { 2 } else { 5 } { Ok(Shape { path, paint, line }) } else { Err(format!("{about:?} says more")) }
}

/// The file of a number: it is on the second line behind it.
fn place<'a>(id: &str, list: &'a str) -> Result<&'a str, String> {
    let own = list.split("resource 0x").find(|own| own.split(' ').next() == Some(id));
    let file = own.and_then(|own| own.split("(file) ").nth(1)?.split(' ').next());
    file.ok_or_else(|| format!("nothing has the number {id}"))
}

fn paint(tree: &str) -> Result<Paint, String> {
    let elements = elements(tree)?;
    let Some((("gradient", about), items)) = elements.split_first() else { return Err(format!("{tree} is no paint")) };
    let stop = |(element, about): &(&str, About)| match (*element, about.len()) {
        ("item", 2) => Ok((number(about, "offset")?, colour(about, "color")?)),
        _ => Err(format!("{element} {about:?} is no colour of a paint")),
    };
    let stops = items.iter().map(stop).collect::<Result<_, _>>()?;
    let place = |x: &str, y: &str| Ok::<_, String>([number(about, x)?, number(about, y)?]);
    // (0 is one that goes along a way, 1 one that goes to all sides. `aapt2` adds that it is not turned.)
    match (text(about, "type")?, number(about, "angle")?, about.len()) {
        ("0", 0.0, 6) => Ok(Paint::Linear([place("startX", "startY")?, place("endX", "endY")?], stops)),
        ("1", 0.0, 5) => Ok(Paint::Radial(place("centerX", "centerY")?, number(about, "gradientRadius")?, stops)),
        _ => Err(format!("{about:?} is no paint")),
    }
}
