//! What `--requests` prints: everything that the program could ever send to somebody.

use alloc::format;
use alloc::string::String;
use atlas_gate::ask::{Ask, Source};

/// The same text whenever it is asked for, and wherever: `docs/parts/ask.md` has it, too.
pub fn all() -> String {
    let mut out = String::from(
        "| name | who is asked | for what | how often | at most | how much is let in | different requests |\n\
         |---|---|---|---|---:|---:|---:|\n",
    );
    let of = |source: Source| Ask::every().filter(move |ask| ask.source() == source);
    for source in Source::ALL {
        let about = source.about();
        out += &format!(
            "| {} | {} | {} | once in {} hours | {} in 24 hours | {} bytes | {} |\n",
            about.name,
            about.host,
            about.what,
            about.every / 3600,
            about.a_day,
            about.most,
            of(source).count()
        );
    }
    for source in Source::ALL {
        let about = source.about();
        out += &format!(
            "\nThe first and the last one of {}, by HTTPS to {}, port 443. All others differ from them in the two dates only. \
             The answers: {}.\n",
            about.name, about.host, about.credit
        );
        for ask in of(source).take(1).chain(of(source).next_back()) {
            // Each line a little to the right, and without the mark for its end that a terminal does not
            // show.
            out += "\n    ";
            let text = ask.text();
            for c in text.strip_suffix("\r\n\r\n").unwrap_or(&text).chars().filter(|c| *c != '\r') {
                out.push(c);
                if c == '\n' {
                    out += "    ";
                }
            }
            out += "\n";
        }
    }
    out
}
