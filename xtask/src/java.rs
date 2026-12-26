//! Compares what Java is asked for by its name, by the debug package (`crates/atlas_window/src/ndk/java.rs`) and by the one that may
//! use the internet (`crates/atlas_sys/src/java/names.rs`), with a platform of the SDK. Its `android.jar` has every class that a
//! program may use, and what is in it; `javap`, which comes with Java, says that in words. Beside it lies a list that says since
//! which Android each of these is there.
//!
//! A name that is not there is no mistake that a compiler would find: the phone says so, and somebody has to have it in hand.

use super::apk::{java, newest, run};
use super::sdk_roots;
use atlas_window::ndk::java::names;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// Something that a class has, as `javap` says it.
#[derive(Debug, PartialEq, Eq)]
struct Found<'a> {
    /// As it is written in a program without Java: `android/net/Uri`.
    class: String,
    name: &'a str,
    /// What it takes and gives, or what it is.
    descriptor: &'a str,
    fixed: bool,
    is_static: bool,
    /// What a constant is.
    value: Option<&'a str>,
}

/// All that programs may use, out of what `javap -s -constants` says of some classes.
fn found(text: &str) -> Vec<Found<'_>> {
    let (mut out, mut class) = (Vec::new(), "");
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let words = line.trim_start();
        if words.len() == line.len() {
            // `public final class android.a.B<C> extends D {`
            let named = [" class ", " interface "].iter().find_map(|kind| line.split_once(kind));
            class = named.map_or(class, |(_, rest)| rest.split([' ', '<', '{']).next().unwrap_or_default());
            continue;
        }
        let Some(descriptor) = lines.peek().and_then(|next| next.trim_start().strip_prefix("descriptor: ")) else { continue };
        let Some(declared) = words.strip_prefix("public ").and_then(|words| words.strip_suffix(';')) else { continue };
        let (declared, value) = declared.split_once(" = ").map_or((declared, None), |(declared, value)| (declared, Some(value)));
        // Of a function the name stands before its brackets, and a class makes one of its kind under its own.
        let name = declared.split('(').next().and_then(|before| before.split(' ').next_back()).unwrap_or_default();
        out.push(Found {
            class: class.replace('.', "/"),
            name: if name == class { "<init>" } else { name },
            descriptor,
            fixed: declared.contains("final "),
            is_static: declared.contains("static "),
            value,
        });
    }
    out
}

/// Since which Android a class is there with something that it has: a name, or one with what it takes and gives, or nothing for the
/// class itself. What it has from another class stands there in the list. (`None`: not at all, or not any more.)
fn since(versions: &str, class: &str, what: &str) -> Option<i32> {
    let attribute = |line: &str, name: &str| -> Option<String> {
        let (_, rest) = line.split_once(&format!(" {name}=\""))?;
        rest.split('"').next().map(|value| value.replace("&lt;", "<"))
    };
    let level = |line: &str, otherwise: i32| -> Option<i32> {
        if attribute(line, "removed").is_some() {
            return None;
        }
        // (`37.0` is one, too.)
        attribute(line, "since").map_or(Some(otherwise), |since| since.split('.').next()?.parse().ok())
    };
    let is = |line: &str, kinds: &[&str]| {
        line.trim_start().strip_prefix('<').and_then(|rest| rest.split(' ').next()).is_some_and(|kind| kinds.contains(&kind))
    };
    let named = |line: &str, name: &str| attribute(line, "name").is_some_and(|there| there == name);
    let mut lines = versions.lines().skip_while(|line| !(is(line, &["class"]) && named(line, class)));
    let its_own = level(lines.next()?, 1)?;
    if what.is_empty() {
        return Some(its_own);
    }
    let inside: Vec<&str> = lines.take_while(|line| line.trim() != "</class>").collect();
    if let Some(line) = inside.iter().find(|line| is(line, &["method", "field"]) && named(line, what)) {
        return level(line, its_own);
    }
    let above = inside.iter().filter(|line| is(line, &["extends", "implements"]));
    above.filter_map(|line| Some(level(line, its_own)?.max(since(versions, &attribute(line, "name")?, what)?))).min()
}

/// What is wrong with a line of what is asked for, if something is.
fn wrong(line: &str, there: &[Found], versions: &str) -> Option<String> {
    let words: Vec<&str> = line.splitn(5, ' ').collect();
    let [from, kind, class, name, what] = words[..] else { return Some("not such a line".into()) };
    let is_it = |found: &&Found| {
        let of_that_kind = match kind {
            "New" => found.name == "<init>",
            "Method" => !found.is_static && found.descriptor.starts_with('('),
            "Static" => found.is_static && found.descriptor.starts_with('('),
            "Field" => found.is_static && !found.descriptor.starts_with('('),
            // (What it is has gone into the program. If it could change, that would be wrong one day.)
            "Constant" => found.is_static && found.fixed,
            _ => false,
        };
        let is_what = if kind == "Constant" { found.value == Some(what) } else { found.descriptor == what };
        found.class == class && found.name == name && of_that_kind && is_what
    };
    // (Of a class that nobody has, `javap` has not said a word.)
    let is_there = if kind == "Class" { there.iter().any(|found| found.class == class) } else { there.iter().filter(is_it).count() == 1 };
    if !is_there {
        let others: Vec<&Found> = there.iter().filter(|found| found.class == class && found.name == name).collect();
        return Some(format!("android.jar has something else: {others:?}"));
    }
    let named = match kind {
        "Class" => String::new(),
        "Field" | "Constant" => name.to_string(),
        _ => format!("{name}{what}"),
    };
    match since(versions, class, &named) {
        None => Some("nobody says since when that is there".into()),
        Some(since) if from.parse().map_or(true, |from: i32| from < since) => Some(format!("there from {since} on")),
        Some(_) => None,
    }
}

/// The lines that are wrong, and why.
fn all_wrong(lines: &[String], there: &[Found], versions: &str) -> Vec<String> {
    lines.iter().filter_map(|line| Some(format!("{line}: {}", wrong(line, there, versions)?))).collect()
}

/// The newest platform of the SDK, if there is one, and with it the list of versions.
fn platform() -> Option<(PathBuf, String)> {
    let platform = sdk_roots().iter().find_map(|sdk| newest(&sdk.join("platforms"), "data/api-versions.xml"))?;
    let versions = fs::read_to_string(platform.join("data/api-versions.xml")).ok()?;
    platform.join("android.jar").is_file().then_some((platform, versions))
}

/// What `javap` says of the classes that are asked for something.
fn classes(platform: &Path, lines: &[String]) -> Result<String, String> {
    let names: BTreeSet<String> = lines.iter().filter_map(|line| Some(line.split(' ').nth(2)?.replace('/', "."))).collect();
    run(java("javap").arg("-classpath").arg(platform.join("android.jar")).args(["-s", "-constants"]).args(names))
}

/// A table with one mistake in it, for each kind there is. If one is accepted the whole check is worth nothing.
fn mistakes(lines: &[String]) -> Vec<(&'static str, Vec<String>)> {
    let with = |what: &'static str, from: &str, to: &str| {
        let mut wrong = lines.to_vec();
        let line = wrong.iter_mut().find(|line| line.contains(from)).unwrap_or_else(|| panic!("nothing to try this with: {what}"));
        *line = line.replacen(from, to, 1);
        (what, wrong)
    };
    vec![
        with("another number in the place of a text", "(Ljava/lang/String;II)", "(III)"),
        with("a function that gives something else", "()J", "()I"),
        with("a function of the class that is asked of a thing", " Static ", " Method "),
        with("a function of a thing that is asked of the class", " Method ", " Static "),
        with("a constant that is something else", "REASON_ANR 6", "REASON_ANR 5"),
        with("a text that is another one", "\"is_pending\"", "\"pending\""),
        with("a class that is not there", "MediaStore$Downloads", "MediaStore$Download"),
        with(
            "a class that an older Android does not have",
            "30 Method android/app/ApplicationExitInfo",
            "29 Method android/app/ApplicationExitInfo",
        ),
        with("a constant that is newer than its class", "33 Constant", "32 Constant"),
        with("a class that is not there, of which nothing else is wanted", "Class java/net/UnknownHost", "Class java/net/NoSuchHost"),
    ]
}

/// For `abi`: compares, and writes down what was accepted.
pub fn write(root: &Path) -> Result<(), String> {
    let Some((platform, versions)) = platform() else {
        println!("abi: there is no platform of the Android SDK here, so nobody has looked at what Java is asked for");
        return Ok(());
    };
    let lines = names();
    let classes = classes(&platform, &lines)?;
    let there = found(&classes);
    let problems = all_wrong(&lines, &there, &versions);
    if !problems.is_empty() {
        return Err(format!("abi: Java has something else than what it is asked for:\n  {}", problems.join("\n  ")));
    }
    let wrong = mistakes(&lines);
    for (what, lines) in &wrong {
        if all_wrong(lines, &there, &versions).len() != 1 {
            return Err(format!("abi: nobody minds {what}: the check is void"));
        }
    }
    let mut text = format!(
        "# Each line was found in the android.jar of the SDK ({}): from which Android on it is\n\
         # asked for, what it is, the class that has it, its name, and what it takes and gives, or what it is.\n\
         # Regenerate: cargo run -p xtask -- abi\n",
        platform.file_name().unwrap_or_default().to_string_lossy()
    );
    lines.iter().for_each(|line| writeln!(text, "{line}").expect("a text"));
    let dest = "crates/atlas_window/abi/java.txt";
    fs::write(root.join(dest), text).map_err(|e| format!("abi: {dest}: {e}"))?;
    println!("abi: wrote {dest} ({} lines, {} mistakes rejected)", lines.len(), wrong.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As `javap` and the list of versions write it, with names that nobody has.
    const CLASSES: &str = "\
Compiled from \"Kite.java\"
public class toys.Kite<T extends java.lang.Object> implements toys.Toy {
  public static final int RED = 3;
    descriptor: I

  public static final java.lang.String STRING = \"a = b\";
    descriptor: Ljava/lang/String;

  public static final toys.Wind WIND;
    descriptor: Ltoys/Wind;

  public toys.Kite(int);
    descriptor: (I)V

  protected void hide();
    descriptor: ()V

  public final int fly(toys.Wind, java.lang.String) throws toys.Rain;
    descriptor: (Ltoys/Wind;Ljava/lang/String;)I

  public static <T> toys.Kite<T> make();
    descriptor: ()Ltoys/Kite;
}
Compiled from \"Kite.java\"
public interface toys.Kite$Tail {
  public abstract int fly();
    descriptor: ()I

  public abstract void hold();
    descriptor: ()V

  public abstract void turn();
    descriptor: ()V
}
";
    const VERSIONS: &str = "\
<api version=\"4\">
\t<class name=\"toys/Toy\" since=\"30\">
\t\t<method name=\"hold()V\"/>
\t\t<method name=\"turn()V\" since=\"34\"/>
\t</class>
\t<class name=\"toys/Kite$Tail\" since=\"31\">
\t\t<implements name=\"toys/Toy\"/>
\t\t<method name=\"fly()I\"/>
\t</class>
\t<class name=\"toys/Kite\" since=\"29\">
\t\t<extends name=\"toys/Toy\" since=\"40\"/>
\t\t<method name=\"&lt;init>(I)V\"/>
\t\t<method name=\"fly(Ltoys/Wind;Ljava/lang/String;)I\" since=\"33\"/>
\t\t<method name=\"make()Ltoys/Kite;\" since=\"37.0\"/>
\t\t<field name=\"RED\" deprecated=\"30\"/>
\t\t<field name=\"STRING\"/>
\t\t<field name=\"WIND\" removed=\"35\"/>
\t</class>
</api>
";

    #[test]
    fn what_java_is_asked_for_has_to_be_there_as_it_is_written() {
        let there = found(CLASSES);
        let names: Vec<(&str, &str)> = there.iter().map(|found| (found.class.as_str(), found.name)).collect();
        let kite = ["RED", "STRING", "WIND", "<init>", "fly", "make"].map(|name| ("toys/Kite", name));
        assert_eq!(names, [&kite[..], &["fly", "hold", "turn"].map(|name| ("toys/Kite$Tail", name))].concat());
        let look = |line: &str| wrong(line, &there, VERSIONS);
        for right in [
            "29 Constant toys/Kite RED 3",
            "29 Constant toys/Kite STRING \"a = b\"",
            "29 New toys/Kite <init> (I)V",
            "33 Method toys/Kite fly (Ltoys/Wind;Ljava/lang/String;)I",
            "37 Static toys/Kite make ()Ltoys/Kite;",
            "31 Method toys/Kite$Tail fly ()I",
            "31 Method toys/Kite$Tail hold ()V",
            "34 Method toys/Kite$Tail turn ()V",
            "29 Class toys/Kite class -",
        ] {
            assert_eq!(look(right), None, "{right}");
        }
        for (mistake, why) in [
            ("29 Constant toys/Kite RED 4", "something else"),
            ("29 Constant toys/Kite STRING \"a\"", "something else"),
            ("29 New toys/Kite <init> ()V", "something else"),
            ("33 Method toys/Kite fly (Ltoys/Wind;)I", "something else"),
            ("33 Static toys/Kite fly (Ltoys/Wind;Ljava/lang/String;)I", "something else"),
            ("37 Method toys/Kite make ()Ltoys/Kite;", "something else"),
            ("29 Field toys/Kite make ()Ltoys/Kite;", "something else"),
            ("29 Method toys/Kite hide ()V", "something else"),
            ("29 Method toys/Kites fly ()I", "something else"),
            ("33 Method toys/Kite fly", "not such a line"),
            // One is newer than its class, one as new as that, and two stand where the class has them from.
            ("32 Method toys/Kite fly (Ltoys/Wind;Ljava/lang/String;)I", "from 33 on"),
            ("30 Method toys/Kite$Tail fly ()I", "from 31 on"),
            ("30 Method toys/Kite$Tail hold ()V", "from 31 on"),
            ("33 Method toys/Kite$Tail turn ()V", "from 34 on"),
            ("36 Static toys/Kite make ()Ltoys/Kite;", "from 37 on"),
            ("40 Field toys/Kite WIND Ltoys/Wind;", "nobody says"),
            ("28 Class toys/Kite class -", "from 29 on"),
            ("29 Class toys/Kites class -", "something else"),
        ] {
            assert!(look(mistake).is_some_and(|said| said.contains(why)), "{mistake}: {:?}", look(mistake));
        }
    }

    /// The same with the real ones, where they are.
    #[test]
    fn the_sdk_has_all_that_java_is_asked_for() {
        let Some((platform, versions)) = platform() else { return };
        let lines = names();
        let classes = classes(&platform, &lines).expect("javap");
        assert_eq!(all_wrong(&lines, &found(&classes), &versions), [""; 0]);
        for (what, lines) in mistakes(&lines) {
            assert_eq!(all_wrong(&lines, &found(&classes), &versions).len(), 1, "{what}");
        }
    }
}
