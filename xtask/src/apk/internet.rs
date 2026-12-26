//! The package that can use the internet (`apk --internet`, `docs/parts/ask.md`): the same program, but that there is a switch in it. Whoever
//! turns that on has the northern lights as strong as they are now, for which one server is asked 24 times a day at most. What everybody
//! else gets has neither the switch nor any way to ask somebody. What is not the same:
//!
//! - its manifest asks Android for the permission, for no other one, and forbids every connection that is not secret;
//! - its version says that it is this one, and so does Android's own page about the program;
//! - its library has the connection, the switch and the page for it.
//!
//! For Android both are one and the same program, with the same number, and they are signed with the same key. So each can be
//! installed over the other when somebody changes their mind.

/// What its manifest says otherwise than the one for everybody.
pub const INSTEAD: [(&str, &str); 3] = [
    ("@VERSION@", "@VERSION@-internet"),
    (
        "  <!-- Vulkan 1.1 -->\n",
        "  <!-- For one question to one server, once somebody has turned that on (docs/parts/ask.md). -->\n  \
         <uses-permission android:name=\"android.permission.INTERNET\"/>\n  <!-- Vulkan 1.1 -->\n",
    ),
    // (Nobody in the program would begin one. But some Androids go by an address in a certificate, and that is one of these.)
    ("android:hasCode=\"false\"", "android:usesCleartextTraffic=\"false\" android:hasCode=\"false\""),
];

pub fn manifest(everybodys: &str) -> String {
    INSTEAD.iter().fold(everybodys.to_string(), |text, (all, own)| text.replace(all, own))
}
