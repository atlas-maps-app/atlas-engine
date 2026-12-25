//! `abi`, for `atlas_sys`: whether it declares the system's functions, numbers and structures as the headers
//! of macOS and of Android do, on every processor that they are for. What it declares is read out of `c.rs`
//! as it stands there, written as C, and judged by the compilers that come with the headers. They look at
//! types only. That the functions are there, too, is what `links` is for.
//!
//! On a Linux with GNU's library it is this library's headers that judge, and nothing else is asked: there are
//! none of them on the machine this was written on, but on those where GitHub runs the tests (`tests`).

use super::{cargo, find_in_ndk, run};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const DECLARED: &str = "crates/atlas_sys/src/c.rs";
const ACCEPTED: &str = "crates/atlas_sys/abi/accepted.txt";

/// A system on a processor: what `cfg` says there, and what the compiler calls it.
struct Target {
    name: &'static str,
    triple: &'static str,
    os: &'static str,
    env: &'static str,
    arch: &'static str,
    width: &'static str,
}

/// The oldest Android is the one that the program for it asks for.
#[rustfmt::skip]
const TARGETS: [Target; 7] = [
    Target { name: "macos-arm64", triple: "arm64-apple-macos11", os: "macos", env: "", arch: "aarch64", width: "64" },
    Target { name: "macos-x86_64", triple: "x86_64-apple-macos11", os: "macos", env: "", arch: "x86_64", width: "64" },
    Target { name: "android-arm64", triple: "aarch64-linux-android29", os: "android", env: "", arch: "aarch64", width: "64" },
    Target { name: "android-x86_64", triple: "x86_64-linux-android29", os: "android", env: "", arch: "x86_64", width: "64" },
    Target { name: "android-riscv64", triple: "riscv64-linux-android35", os: "android", env: "", arch: "riscv64", width: "64" },
    Target { name: "android-arm", triple: "armv7a-linux-androideabi29", os: "android", env: "", arch: "arm", width: "32" },
    Target { name: "android-x86", triple: "i686-linux-android29", os: "android", env: "", arch: "x86", width: "32" },
];

/// A Linux with GNU's library on this kind of processor.
fn linux(arch: &'static str) -> Option<Target> {
    let name = match arch {
        "aarch64" => "linux-arm64",
        "x86_64" => "linux-x86_64",
        _ => return None,
    };
    Some(Target { name, triple: "", os: "linux", env: "gnu", arch, width: "64" })
}

/// This machine, if it is one of those.
fn this_linux() -> Option<Target> {
    if cfg!(all(target_os = "linux", target_env = "gnu")) { linux(std::env::consts::ARCH) } else { None }
}

/// Those that only a Mac has: where its loader is, and what a question by HTTPS takes.
const OF_A_MAC: [&str; 7] = [
    "Block.h",
    "CoreFoundation/CoreFoundation.h",
    "Network/Network.h",
    "Security/Security.h",
    "dispatch/dispatch.h",
    "mach-o/dyld.h",
    "stdbool.h",
];

const HEADERS: [&str; 15] = [
    "errno.h",
    "fcntl.h",
    "math.h",
    "pthread.h",
    "signal.h",
    "stddef.h",
    "stdint.h",
    "stdio.h",
    "stdlib.h",
    "string.h",
    "sys/file.h",
    "sys/stat.h",
    "sys/types.h",
    "time.h",
    "unistd.h",
];

/// The headers for Linux and Android have these only for who wants GNU's functions, and another `strerror_r` then.
const GNU: [&str; 2] = ["sincos", "pthread_setname_np"];

/// Our structures, what the headers call them, and how both call the fields that are used. Of the others there
/// is room.
const STRUCTURES: [(&str, &str, Fields); 3] = [
    ("Moment", "struct timespec", &[("seconds", "tv_sec"), ("nanoseconds", "tv_nsec")]),
    ("SinCos", "struct __double2", &[("sin", "__sinval"), ("cos", "__cosval")]),
    ("About", "struct stat", &[("mode", "st_mode")]),
];
type Fields = &'static [(&'static str, &'static str)];

/// What `cfg` says of a condition.
fn holds(condition: &str, target: &Target) -> bool {
    let condition = condition.trim();
    let inside = |of: &str| condition.strip_prefix(of).and_then(|c| c.trim_end().strip_suffix(')'));
    if let Some(all) = inside("any(") {
        return split(all).iter().any(|c| holds(c, target));
    }
    if let Some(all) = inside("all(") {
        return split(all).iter().all(|c| holds(c, target));
    }
    if let Some(other) = inside("not(") {
        return !holds(other, target);
    }
    let (key, value) = condition.split_once('=').unwrap_or_else(|| panic!("{DECLARED}: what is `{condition}`?"));
    let is = match key.trim() {
        "target_vendor" => {
            if target.os == "macos" {
                "apple"
            } else {
                "unknown"
            }
        }
        "target_os" => target.os,
        "target_arch" => target.arch,
        "target_pointer_width" => target.width,
        "target_env" => target.env,
        other => panic!("{DECLARED}: what is `{other}`?"),
    };
    value.trim().trim_matches('"') == is
}

/// Splits at the commas that are not inside of brackets.
fn split(list: &str) -> Vec<String> {
    let (mut out, mut depth) = (vec![String::new()], 0);
    for c in list.chars() {
        depth += i32::from("([{<".contains(c)) - i32::from(")]}".contains(c) || (c == '>' && !out[out.len() - 1].ends_with('-')));
        if c == ',' && depth == 0 { out.push(String::new()) } else { out.last_mut().expect("one").push(c) }
    }
    out.iter().map(|part| part.trim().to_string()).filter(|part| !part.is_empty()).collect()
}

/// Something that is declared: what stands before it in `#[...]`, its text up to `;` or `{`, and what is in
/// the braces.
struct Item {
    attributes: Vec<String>,
    head: String,
    body: Option<String>,
}

/// Up to the bracket that closes what is open already, and what follows it.
fn close(text: &str) -> (&str, &str) {
    let mut depth = 1;
    let end = text.char_indices().find(|&(_, c)| {
        depth += i32::from("([{".contains(c)) - i32::from(")]}".contains(c));
        depth == 0
    });
    let (end, _) = end.unwrap_or_else(|| panic!("{DECLARED}: a bracket stays open"));
    (&text[..end], text[end + 1..].trim_start())
}

/// The items of a module, a block or a file without comments.
fn items(text: &str) -> Vec<Item> {
    let (mut rest, mut out, mut attributes) = (text.trim_start(), Vec::new(), Vec::new());
    while !rest.is_empty() {
        if let Some(attribute) = rest.strip_prefix("#[") {
            let (attribute, after) = close(attribute);
            attributes.push(attribute.to_string());
            rest = after;
            continue;
        }
        if rest.starts_with("use ") || rest.starts_with("pub use ") {
            attributes.clear();
            rest = rest.split_once(';').expect("the end of `use`").1.trim_start();
            continue;
        }
        let mut depth = 0;
        let end = rest.char_indices().find(|&(_, c)| {
            depth += i32::from("([".contains(c)) - i32::from(")]".contains(c));
            depth == 0 && ";{".contains(c)
        });
        let (end, _) = end.unwrap_or_else(|| panic!("{DECLARED}: `{rest}` has no end"));
        let head = rest[..end].split_whitespace().collect::<Vec<_>>().join(" ");
        let (body, after) = match rest[end..].strip_prefix('{') {
            Some(body) => {
                let (body, after) = close(body);
                (Some(body.to_string()), after)
            }
            None => (None, rest[end + 1..].trim_start()),
        };
        out.push(Item { attributes: std::mem::take(&mut attributes), head, body });
        rest = after;
    }
    out
}

/// What is declared for one target.
#[derive(Default)]
struct Declared {
    /// Other names for types.
    types: BTreeMap<String, String>,
    /// Name, type and value.
    numbers: Vec<[String; 3]>,
    /// Name, and name and type of each field.
    structures: BTreeMap<String, Vec<(String, String)>>,
    /// The name that is linked, the types of the arguments, and that of the result.
    functions: Vec<(String, Vec<String>, String)>,
    /// Name and type.
    variables: Vec<(String, String)>,
}

impl Declared {
    fn collect(&mut self, text: &str, target: &Target) {
        for Item { attributes, head, body } in items(text) {
            let inside = |a: &str, of: &str| a.strip_prefix(of).and_then(|a| a.strip_suffix(')')).map(split);
            if attributes.iter().filter_map(|a| inside(a, "cfg(")).any(|c| !holds(&c.join(","), target)) {
                continue;
            }
            // `link_name = "..."`, by itself or behind a condition.
            let given = attributes.iter().filter_map(|a| match inside(a, "cfg_attr(") {
                Some(parts) => holds(&parts[0], target).then(|| parts[1].clone()),
                None => Some(a.clone()),
            });
            let linked = given.filter_map(|a| Some(a.strip_prefix("link_name = ")?.trim_matches('"').to_string())).next();
            let head = head.strip_prefix("pub ").unwrap_or(&head);
            let (kind, what) = head.split_once(' ').unwrap_or_else(|| panic!("{DECLARED}: what is `{head}`?"));
            let pair = |text: &str, at: &str| {
                let (a, b) = text.split_once(at).unwrap_or_else(|| panic!("{DECLARED}: `{text}` has no `{at}`"));
                (a.trim().trim_start_matches("pub ").to_string(), b.trim().to_string())
            };
            match (kind, body) {
                ("impl", _) | ("fn", Some(_)) => {}
                ("mod" | "unsafe", Some(body)) => self.collect(&body, target),
                ("type", None) => drop({
                    let (name, is) = pair(what, "=");
                    self.types.insert(name, is)
                }),
                ("const", None) => {
                    let ((name, rest), of) = (pair(what, ":"), pair);
                    let (is, value) = of(&rest, "=");
                    self.numbers.push([name, is, value]);
                }
                ("static", None) => self.variables.push(pair(what, ":")),
                ("struct", Some(body)) => {
                    drop(self.structures.insert(what.to_string(), split(&body).iter().map(|f| pair(f, ":")).collect()))
                }
                // `Object`, which is nothing but room.
                ("struct", None) => {
                    let (name, room) = pair(what, "(");
                    let room = room.trim_start_matches("UnsafeCell<").trim_end_matches(')').trim_end_matches('>').to_string();
                    self.structures.insert(name, vec![("room".to_string(), room)]);
                }
                ("fn", None) => {
                    let (name, rest) = pair(what, "(");
                    let (arguments, result) = close(&rest);
                    let arguments = split(arguments).iter().map(|a| if a == "..." { a.clone() } else { pair(a, ":").1 }).collect();
                    let result = result.strip_prefix("-> ").unwrap_or("()").to_string();
                    // (`stat$INODE64` is what macOS's header makes of `stat`, and `__xpg_strerror_r` what GNU's makes
                    // of `strerror_r`.)
                    let name = linked.unwrap_or(name).split('$').next().expect("a name").trim_start_matches("__xpg_").to_string();
                    self.functions.push((name, arguments, result));
                }
                _ => panic!("{DECLARED}: what is `{head}`?"),
            }
        }
    }

    /// The value of a number, or of the one that it is called after.
    fn number(&self, text: &str) -> Option<i64> {
        let digits = text.replace('_', "");
        let parsed = match (digits.strip_prefix("0x"), digits.strip_prefix("0o")) {
            (Some(hex), _) => i64::from_str_radix(hex, 16),
            (_, Some(octal)) => i64::from_str_radix(octal, 8),
            _ => digits.parse(),
        };
        parsed.ok().or_else(|| self.numbers.iter().find(|n| n[0] == text).and_then(|n| self.number(&n[2])))
    }

    /// A type as C, by its name in the headers if it has one there.
    fn c_type(&self, rust: &str, target: &Target) -> String {
        let c = |rust: &str| self.c_type(rust, target);
        // The function of a closure gets the closure itself first, of which C says nothing.
        if let Some(function) = rust.strip_prefix("*const Closure<").and_then(|r| r.strip_suffix('>')) {
            let function = self.types.get(function).unwrap_or_else(|| panic!("{DECLARED}: what is `{function}`?"));
            let without = function.replace("(Itself, ", "(").replace("(Itself)", "()");
            assert!(without != *function, "{DECLARED}: `{function}` does not get its closure first");
            return c(&without).replace("(*)()", "(*)(void)").replacen("(*)", "(^)", 1);
        }
        if let Some((of, count)) = rust.strip_prefix('[').and_then(|r| r.strip_suffix(']')).and_then(|r| r.split_once("; ")) {
            return format!("{} [{count}]", c(of));
        }
        if let Some(to) = rust.strip_prefix("*const ") {
            return format!("{} const *", c(to));
        }
        if let Some(to) = rust.strip_prefix("*mut ") {
            return format!("{} *", c(to));
        }
        if let Some(function) = rust.strip_prefix("Option<").and_then(|r| r.strip_suffix('>')) {
            return c(function);
        }
        if let Some(function) = rust.strip_prefix("unsafe ").unwrap_or(rust).strip_prefix("extern \"C\" fn(") {
            let (arguments, result) = close(function);
            let arguments: Vec<String> = split(arguments).iter().map(|a| c(a)).collect();
            return format!("{} (*)({})", c(result.strip_prefix("-> ").unwrap_or("()")), arguments.join(", "));
        }
        let wide = target.width == "32"; // the functions that take 64 bits have names and types of their own
        match rust {
            "c_int" => "int",
            "c_uint" => "unsigned int",
            "c_long" => "long",
            "core::ffi::c_ulong" => "unsigned long",
            "c_char" => "char",
            "c_double" => "double",
            "c_void" | "()" | "!" => "void",
            "u8" => "uint8_t",
            "u16" => "uint16_t",
            "u32" => "uint32_t",
            "u64" => "uint64_t",
            "i64" => "int64_t",
            "usize" => "size_t",
            "isize" => "ssize_t",
            "Offset" => {
                if wide {
                    "off64_t"
                } else {
                    "off_t"
                }
            }
            "Moment" => "struct timespec",
            "SinCos" => "struct __double2",
            "About" => {
                if wide {
                    "struct stat64"
                } else {
                    "struct stat"
                }
            }
            "Clock" => "clockid_t",
            "Handler" => "Handler",
            "ThreadId" => "pthread_t",
            "ThreadKey" => "pthread_key_t",
            "Lock" => "pthread_mutex_t",
            "HowLock" => "pthread_mutexattr_t",
            "Condition" => "pthread_cond_t",
            "HowCondition" => "pthread_condattr_t",
            "HowThread" => "pthread_attr_t",
            "bool" => "bool",
            "i32" => "int32_t",
            "Endpoint" => "nw_endpoint_t",
            "Parameters" => "nw_parameters_t",
            "Privacy" => "nw_privacy_context_t",
            "Connection" => "nw_connection_t",
            "Context" => "nw_content_context_t",
            "Failure" => "nw_error_t",
            "ProtocolOptions" => "nw_protocol_options_t",
            "SecretOptions" => "sec_protocol_options_t",
            "Metadata" => "sec_protocol_metadata_t",
            "Shown" => "sec_trust_t",
            "Trust" => "SecTrustRef",
            "Reason" => "CFErrorRef",
            "Queue" => "dispatch_queue_t",
            "HowQueue" => "dispatch_queue_attr_t",
            "Data" => "dispatch_data_t",
            "Dispatched" => "dispatch_object_t",
            "State" => "nw_connection_state_t",
            "Domain" => "nw_error_domain_t",
            "Version" => "tls_protocol_version_t",
            other => match self.types.get(other) {
                Some(is) => return c(is),
                None => panic!("{DECLARED}: what is `{other}` in C?"),
            },
        }
        .to_string()
    }

    /// Everything that is declared, as lines of C that a compiler accepts if they are true.
    fn lines(&self, target: &Target) -> Vec<String> {
        let c = |rust: &str| self.c_type(rust, target);
        let mut out = vec!["typedef void (*Handler)(int);".to_string()];
        for (name, fields) in &self.structures {
            let mut fields_in_c = String::new();
            for (field, is) in fields {
                let array = is.strip_prefix('[').and_then(|a| a.strip_suffix(']')).and_then(|a| a.split_once("; "));
                match array {
                    Some((of, count)) => write!(fields_in_c, "{} {field}[{}]; ", c(of), self.number(count).expect("a number")).unwrap(),
                    None => write!(fields_in_c, "{} {field}; ", c(is)).unwrap(),
                }
            }
            out.push(format!("struct {name} {{ {fields_in_c}}};"));
        }
        let mut assert = |what: String| out.push(format!("_Static_assert({what}, \"\");"));
        for (name, theirs, fields) in STRUCTURES.iter().filter(|(name, ..)| self.structures.contains_key(*name)) {
            let theirs = if *name == "About" { &c("About") } else { *theirs };
            let enough = if *name == "About" { ">=" } else { "==" };
            assert(format!("sizeof(struct {name}) {enough} sizeof({theirs})"));
            assert(format!("_Alignof(struct {name}) {enough} _Alignof({theirs})"));
            for (ours, field) in *fields {
                assert(format!("offsetof(struct {name}, {ours}) == offsetof({theirs}, {field})"));
                assert(format!(
                    "__builtin_types_compatible_p(__typeof__(((struct {name} *)0)->{ours}), __typeof__((({theirs} *)0)->{field}))"
                ));
            }
        }
        for (name, is) in &self.types {
            let theirs = c(name);
            if is == "Object" {
                assert(format!("sizeof(struct Object) >= sizeof({theirs})"));
                assert(format!("_Alignof(struct Object) >= _Alignof({theirs})"));
            } else if theirs != c(is) {
                assert(format!("sizeof({}) == sizeof({theirs})", c(is)));
                // An address has no sign.
                if !["Handler", "ThreadId"].contains(&name.as_str()) && !is.starts_with('*') {
                    assert(format!("(({})-1 < 0) == (({theirs})-1 < 0)", c(is)));
                }
            }
        }
        let (called_after, numbers): (Vec<_>, Vec<_>) =
            self.numbers.iter().partition(|[_, _, value]| self.numbers.iter().any(|n| n[0] == *value));
        for [name, _, value] in numbers {
            // (Where a field is was compared above.)
            if let Some(value) = self.number(value).filter(|_| name != "MODE_AT") {
                assert(format!("(long long)({name}) == {value}"));
            }
        }
        // No header has the name of a number that is ours, and is called after another one. But the list of what was accepted
        // has it, so that nobody can call it after a third one without being heard.
        out.extend(called_after.iter().map(|[name, _, value]| format!("enum {{ {name} = {value} }};")));
        for (name, is) in &self.variables {
            out.push(format!("_Static_assert(__builtin_types_compatible_p(__typeof__({name}), {}), \"\");", c(is)));
        }
        for (name, arguments, result) in &self.functions {
            let arguments: Vec<String> = arguments.iter().map(|a| if a == "..." { a.clone() } else { c(a) }).collect();
            let arguments = if arguments.is_empty() { "void".to_string() } else { arguments.join(", ") };
            out.push(format!("{} (*const p_{name})({arguments}) = {name};", c(result)));
        }
        out
    }
}

fn lines_for(declared: &str, target: &Target) -> Vec<String> {
    // (No text in it has two slashes.)
    let code: Vec<&str> = declared.lines().map(|l| l.split("//").next().expect("a part")).collect();
    let mut all = Declared::default();
    all.collect(&code.join("\n"), target);
    all.lines(target)
}

/// All lines, each with the targets that it is for.
fn table(declared: &str) -> String {
    let mut lines: Vec<(String, Vec<&str>)> = Vec::new();
    for target in &TARGETS {
        for line in lines_for(declared, target) {
            match lines.iter_mut().find(|(known, _)| *known == line) {
                Some((_, targets)) => targets.push(target.name),
                None => lines.push((line, vec![target.name])),
            }
        }
    }
    // What is so everywhere comes first, and then what is so for most.
    lines.sort_by_key(|(_, targets)| (usize::MAX - targets.len(), targets.clone()));
    let mut out = String::new();
    let mut before = Vec::new();
    for (line, targets) in lines {
        if targets != before {
            let everywhere = targets.len() == TARGETS.len();
            writeln!(out, "\n[{}]", if everywhere { "everywhere".to_string() } else { targets.join(" ") }).unwrap();
            before = targets;
        }
        writeln!(out, "{line}").unwrap();
    }
    out
}

/// The compiler for a target, and what it has to be told. None if there is none here.
fn compiler(target: &Target) -> Option<Command> {
    let path = match target.os {
        "macos" if cfg!(target_os = "macos") => PathBuf::from("cc"),
        "macos" => return None,
        "linux" => PathBuf::from("cc"),
        _ => find_in_ndk("toolchains/llvm/prebuilt/*/bin", "clang")?,
    };
    let mut cc = Command::new(path);
    if !target.triple.is_empty() {
        cc.args(["-target", target.triple]);
    }
    // (GNU's compiler finds it odd to ask whether a number is below 0 if its type has no such numbers.)
    cc.args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-Wno-unused-const-variable", "-Wno-type-limits", "-fsyntax-only"]);
    Some(cc)
}

/// What a compiler says against the lines. None: nothing.
fn complaint(dir: &Path, target: &Target, lines: &[String]) -> Result<Option<String>, String> {
    let gnu = |line: &&String| GNU.iter().any(|name| line.contains(&format!("p_{name})")));
    let (theirs, rest): (Vec<&String>, Vec<&String>) = lines.iter().partition(gnu);
    // GNU's headers have no more than C itself for who asks for nothing.
    let system = if target.os == "linux" { "#define _XOPEN_SOURCE 700\n" } else { "" };
    for (define, lines) in [(system, rest), ("#define _GNU_SOURCE\n", theirs)] {
        let mut c = define.to_string();
        let of_a_mac = if target.os == "macos" { &OF_A_MAC[..] } else { &[] };
        HEADERS.iter().chain(of_a_mac).for_each(|header| writeln!(c, "#include <{header}>").unwrap());
        lines.iter().for_each(|line| writeln!(c, "{line}").unwrap());
        let file = dir.join(format!("{}.c", target.name));
        fs::write(&file, c).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut cc = compiler(target).expect("asked before");
        let said = cc.arg(&file).output().map_err(|e| format!("cannot start {cc:?}: {e}"))?;
        if !said.status.success() {
            return Ok(Some(String::from_utf8_lossy(&said.stderr).into_owned()));
        }
    }
    Ok(None)
}

/// Declarations with one mistake in them, for each kind there is: what it is, a target where it matters, what
/// stands in `c.rs` and what stands there instead. If one of them is accepted the comparison is worth nothing.
/// (Those for Android matter on another Linux as well.)
const MISTAKES: [(&str, &str, &str, &str); 19] = [
    ("another value", "macos-arm64", "O_CREAT: c_int = 0x200", "O_CREAT: c_int = 0x40"),
    ("the value of the other system", "android-arm64", "O_CLOEXEC: c_int = 0x8_0000", "O_CLOEXEC: c_int = 0x100_0000"),
    ("an argument too few", "macos-x86_64", "most: usize, at: Offset) -> isize", "most: usize) -> isize"),
    ("an argument of half the size", "android-x86_64", "calloc(count: usize, ", "calloc(count: c_int, "),
    (
        "a result of half the size",
        "android-arm64",
        "bytes: *const c_void, count: usize) -> isize",
        "bytes: *const c_void, count: usize) -> c_int",
    ),
    ("a fixed number of arguments", "macos-arm64", "flags: c_int, ...) -> c_int", "flags: c_int, mode: c_int) -> c_int"),
    ("something to write to that is only lent", "android-arm", "getenv(name: *const c_char) -> *mut", "getenv(name: *mut c_char) -> *mut"),
    ("a place in a file that has 32 bits", "android-arm", "link_name = \"lseek64\"", "link_name = \"lseek\""),
    (
        "fields that changed places",
        "android-x86",
        "pub seconds: c_long,\n    pub nanoseconds: c_long,",
        "pub nanoseconds: c_long,\n    pub seconds: c_long,",
    ),
    ("a field in another place", "macos-arm64", "MODE_AT: usize = 4", "MODE_AT: usize = 8"),
    ("a field in the place of another processor", "android-x86_64", "MODE_AT: usize = 24", "MODE_AT: usize = 16"),
    ("too little room", "macos-arm64", "UnsafeCell<[u64; 8]>", "UnsafeCell<[u64; 7]>"),
    ("a lock for a condition", "android-arm64", "pthread_cond_wait(changed: *mut Condition,", "pthread_cond_wait(changed: *mut Lock,"),
    ("a number of another size", "macos-x86_64", "type ThreadKey = core::ffi::c_ulong", "type ThreadKey = c_uint"),
    ("a closure that is told less", "macos-arm64", "fn(Itself, State, Failure)", "fn(Itself, State)"),
    (
        "a closure for something else",
        "macos-x86_64",
        "whole: bool, call: *const Closure<WhenSent>",
        "whole: bool, call: *const Closure<ToFree>",
    ),
    (
        "one thing of the system for another",
        "macos-arm64",
        "nw_connection_cancel(connection: Connection)",
        "nw_connection_cancel(connection: Endpoint)",
    ),
    ("a variable that is something else", "macos-arm64", "default_message: Context", "default_message: Connection"),
    ("the state before", "macos-arm64", "nw_connection_state_ready: State = 3", "nw_connection_state_ready: State = 2"),
];

/// Lets the compilers judge everything, and the mistakes. Returns what was compared.
fn judge(root: &Path) -> Result<String, String> {
    let declared = fs::read_to_string(root.join(DECLARED)).map_err(|e| format!("{DECLARED}: {e}"))?;
    let dir = root.join("target/xtask-system");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let linux = this_linux();
    let targets = linux.as_ref().map_or(&TARGETS[..], std::slice::from_ref);
    let (there, missing): (Vec<&Target>, Vec<&Target>) = targets.iter().partition(|t| compiler(t).is_some());
    let (mut count, mut refused) = (0, 0);
    for target in &there {
        let lines = lines_for(&declared, target);
        if let Some(said) = complaint(&dir, target, &lines)? {
            return Err(format!("{DECLARED} declares something else than the headers for {} have:\n{said}", target.name));
        }
        count += lines.len();
    }
    for (what, name, from, to) in MISTAKES {
        assert!(declared.contains(from), "nothing to try this with: {what}");
        for target in there.iter().filter(|t| t.name.replace("linux", "android") == name) {
            if complaint(&dir, target, &lines_for(&declared.replace(from, to), target))?.is_none() {
                return Err(format!("the compiler for {} has nothing against {what}: the comparison is worth nothing", target.name));
            }
            refused += 1;
        }
    }
    let names = |targets: &[&Target]| targets.iter().map(|t| t.name).collect::<Vec<_>>().join(", ");
    let missing = if missing.is_empty() { String::new() } else { format!("; no headers here for {}", names(&missing)) };
    Ok(format!("{count} lines accepted for {}, {refused} mistakes refused{missing}", names(&there)))
}

/// For ci: compares with the headers that are here.
pub fn check(root: &Path) -> Result<String, String> {
    unchanged(root)?;
    judge(root)
}

/// For ci: whether a program without the standard library has all it needs on Android, and whether the
/// functions that are declared are there from the oldest Android on. Only a linker can say so. (The tests of
/// `atlas_sys` and `ends` call all of them between them.)
///
/// And whether it keeps to itself what it has. For a newer Android the linker offers to other libraries whatever has
/// a name that something in the system has, too.
pub fn links(root: &Path) -> Result<String, String> {
    const TOOLS: &str = "toolchains/llvm/prebuilt/*/bin";
    const NEWER: &str = "35";
    let oldest = TARGETS.iter().find(|t| t.name == "android-arm64").expect("one of them").triple;
    let newer = format!("aarch64-linux-android{NEWER}");
    let there = |name: &str| find_in_ndk(TOOLS, name);
    let (Some(for_oldest), Some(for_newer), Some(nm)) =
        (there(&format!("{oldest}-clang")), there(&format!("{newer}-clang")), there("llvm-nm"))
    else {
        return Ok("no NDK here, so nothing was linked".into());
    };
    // (Another linker makes cargo build everything anew, so each has a folder of its own.)
    let link = |linker: &Path, into: &str, what: &[&str]| {
        let mut linked = cargo(root);
        linked.env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", linker).env("CARGO_TARGET_DIR", root.join(into));
        run(linked.args(what).args(["-q", "--target", "aarch64-linux-android"]));
    };
    const PROGRAMS: [&str; 6] = ["build", "--release", "-p", "ends", "-p", "atlas_app"];
    link(&for_oldest, "target", &PROGRAMS);
    link(&for_oldest, "target", &["test", "--no-run", "-p", "atlas_sys"]);
    link(&for_newer, "target/xtask-android", &PROGRAMS);

    let offers = |library: &Path| -> Result<String, String> {
        let said = Command::new(&nm).args(["-D", "--defined-only", "--format=just-symbols"]).arg(library).output();
        let said = said.map_err(|e| format!("cannot start {}: {e}", nm.display()))?;
        let names = String::from_utf8_lossy(&said.stdout).trim().to_string();
        if said.status.success() { Ok(names) } else { Err(String::from_utf8_lossy(&said.stderr).into_owned()) }
    };
    // The one name that this is about, as the system has it.
    let system = find_in_ndk(&format!("toolchains/llvm/prebuilt/*/sysroot/usr/lib/aarch64-linux-android/{NEWER}"), "libc.so");
    if !offers(&system.ok_or("no libc.so in the NDK")?)?.contains("_Unwind_Resume") {
        return Err(format!("the system of {newer} has no `_Unwind_Resume`, and so this shows nothing"));
    }
    for (folder, program) in ["target", "target/xtask-android"].iter().flat_map(|folder| [(folder, "atlas"), (folder, "ends")]) {
        let program = root.join(folder).join("aarch64-linux-android/release").join(program);
        let names = offers(&program)?;
        if !names.is_empty() {
            return Err(format!("{} offers to every library in the program:\n{names}", program.display()));
        }
    }
    Ok(format!("linked for {oldest} and {newer}, and nothing is handed out"))
}

/// Whether `c.rs` declares what was compared before, for which no compiler is needed.
fn unchanged(root: &Path) -> Result<(), String> {
    let read = |file: &str| fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"));
    let known = read(ACCEPTED)?;
    let known: Vec<&str> = known.lines().filter(|l| !l.starts_with('#')).collect();
    let now = table(&read(DECLARED)?);
    if let Some(line) = now.lines().find(|l| !known.contains(l)) {
        return Err(format!("{DECLARED} declares what was never compared with the headers:\n  {line}\n{ANEW}"));
    }
    if known.join("\n").trim() != now.trim() {
        return Err(format!("{ACCEPTED} has more than {DECLARED} declares, or has it for other targets\n{ANEW}"));
    }
    Ok(())
}

const ANEW: &str = "`cargo run -p xtask -- abi` compares it anew";

/// `abi`: compares, and writes down what was accepted.
pub fn write(root: &Path) -> Result<(), String> {
    let judged = judge(root)?;
    if judged.contains("no headers") || this_linux().is_some() {
        return Err(format!("not everything can be compared here: {judged}"));
    }
    let declared = fs::read_to_string(root.join(DECLARED)).map_err(|e| format!("{DECLARED}: {e}"))?;
    let ndk = find_in_ndk("toolchains/llvm/prebuilt/*/bin", "clang").expect("compared with it");
    let properties = ndk.ancestors().map(|dir| dir.join("source.properties")).find(|file| file.is_file());
    let properties = properties.and_then(|file| fs::read_to_string(file).ok()).unwrap_or_default();
    let ndk = properties.lines().find_map(|l| l.strip_prefix("Pkg.Revision = ")).unwrap_or("unknown").to_string();
    let sdk = Command::new("xcrun").args(["--show-sdk-version"]).output().map_err(|e| format!("xcrun: {e}"))?;
    let text = format!(
        "# What `c.rs` declares, as C. The compilers of macOS's SDK ({}) and of Android's NDK ({ndk}) accepted\n\
         # each line with their own headers, for the targets above it.\n\
         # Regenerate: cargo run -p xtask -- abi\n{}",
        String::from_utf8_lossy(&sdk.stdout).trim(),
        table(&declared)
    );
    let file = root.join(ACCEPTED);
    fs::create_dir_all(file.parent().expect("a folder")).and_then(|()| fs::write(&file, text)).map_err(|e| format!("{ACCEPTED}: {e}"))?;
    println!("abi: wrote {ACCEPTED} ({judged})");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Holds on every machine, also on one without a compiler for C. Where there is one it is asked: on a Linux
    /// nothing else does so, as `ci` needs a Mac.
    #[test]
    fn the_system_is_declared_as_its_headers_declare_it() {
        if let Err(why) = check(&crate::root()) {
            panic!("{why}");
        }
    }

    #[test]
    fn conditions_mean_what_they_mean_to_the_compiler() {
        #[rustfmt::skip]
        let conditions = [
            ("target_vendor = \"apple\"", "macos-arm64 macos-x86_64"),
            ("not(target_vendor = \"apple\")", "android-arm64 android-x86_64 android-riscv64 android-arm android-x86"),
            ("target_env = \"gnu\"", ""),
            ("target_pointer_width = \"32\"", "android-arm android-x86"),
            ("any(target_arch = \"arm\", target_arch = \"x86_64\")", "macos-x86_64 android-x86_64 android-arm"),
            ("all(target_os = \"android\", not(any(target_arch = \"arm\", target_arch = \"x86\")))", "android-arm64 android-x86_64 android-riscv64"),
            ("all(target_os = \"macos\", target_pointer_width = \"32\")", ""),
        ];
        for (condition, expected) in conditions {
            let targets: Vec<&str> = TARGETS.iter().filter(|t| holds(condition, t)).map(|t| t.name).collect();
            assert_eq!(targets.join(" "), expected, "{condition}");
        }
    }

    /// GNU's library is asked only where it is (`this_linux`). Here is all that is not as for Android, whose
    /// headers have judged the rest.
    #[test]
    fn a_linux_differs_from_android_in_a_few_lines() {
        let declared = fs::read_to_string(crate::root().join(DECLARED)).expect("c.rs");
        for (arch, android) in [("aarch64", "android-arm64"), ("x86_64", "android-x86_64")] {
            let ours = lines_for(&declared, &linux(arch).expect("one of them"));
            let theirs = lines_for(&declared, TARGETS.iter().find(|t| t.name == android).expect("one of them"));
            let only =
                |these: &[String], those: &[String]| -> Vec<String> { these.iter().filter(|l| !those.contains(l)).cloned().collect() };
            // A key has no sign, and the last error is found by another name.
            let key = |is: &str| {
                [format!("sizeof({is}) == sizeof(pthread_key_t)"), format!("(({is})-1 < 0) == ((pthread_key_t)-1 < 0)")]
                    .map(|what| format!("_Static_assert({what}, \"\");"))
            };
            let error = |name: &str| format!("int * (*const p_{name})(void) = {name};");
            assert_eq!(only(&ours, &theirs), [&key("unsigned int")[..], &[error("__errno_location")]].concat(), "{arch}");
            assert_eq!(only(&theirs, &ours), [&key("int")[..], &[error("__errno")]].concat(), "{arch}");
        }
    }

    /// Whatever stands in the file has to be compared, or be a mistake: nothing is passed over in silence.
    #[test]
    fn nothing_that_is_declared_is_left_out() {
        let declared = fs::read_to_string(crate::root().join(DECLARED)).expect("c.rs");
        let table = table(&declared);
        for line in declared.lines().map(str::trim) {
            let name = |of: &str| line.strip_prefix(of).map(|rest| rest.split(['(', ':', ' ']).next().expect("a name"));
            // (These two are ours, not the system's.)
            let function = name("pub fn ").filter(|name| *name != "last_error");
            let number = name("pub const ").filter(|name| !["fn", "NOTHING", "MODE_AT"].contains(name));
            // Functions with another name for the system stand under that one.
            let renamed = ["errno", "pthread_cond_timedwait"];
            if let Some(name) = function.filter(|name| !renamed.contains(name)) {
                assert!(table.contains(&format!("p_{name})(")), "{name} is not compared");
            }
            if let Some(name) = name("pub static ") {
                assert!(table.contains(&format!("__typeof__({name})")), "{name} is not compared");
            }
            if let Some(name) = number {
                let lines = [format!("(long long)({name}) == "), format!("enum {{ {name} = ")];
                assert!(lines.iter().any(|line| table.contains(line)), "{name} is not compared");
            }
        }
    }
}
