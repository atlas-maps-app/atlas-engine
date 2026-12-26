# What the program may ask of others (`atlas_gate::ask`, `atlas_live`)

**The program sends nothing to anybody, unless somebody has said `--live kp`, or has turned it on by hand [on a
phone](#on-a-phone-a-switch).** Then it asks one server how strong the northern lights are, eight times a day if all
goes well and never more than 24 times (but for [a clock that somebody keeps setting](#when-it-asks-atlas_live)), and
that is all. This part says what it sends: every request that there will ever be, word for word. `atlas --requests`
prints the same. A Mac has the connection that this takes, and so has [a phone](#on-a-phone-java), but only with [the
package that can use the internet](android.md#the-one-that-can-use-the-internet). The one for everybody has none, says
so, and does not even ask Android for the permission.

- **A request is a place in a list.** An `Ask` is a number of 16 bits, and its text follows from
  that number alone. Whatever number it is, its text is one of the list's: a test tries all 65,536.
- **No function takes a text, a place or a setting.** The one that makes an `Ask` takes a clock, and
  uses the day of it.
- **So all of them can be written out.** A test does that, and compares each with a list that
  somebody has read: `crates/atlas_gate/tests/asks.txt`. Who changes what leaves the program changes
  that file.
- **It is one file, `crates/atlas_gate/src/ask.rs`, that needs nothing of any other**, not even of
  its own crate, and has no `unsafe`. Who wants to know what can leave the program reads its 150
  lines.

## All of it

<!-- What `atlas --requests` prints. -->

| name | who is asked | for what | how often | at most | how much is let in | different requests |
|---|---|---|---|---:|---:|---:|
| kp | kp.gfz.de | the Kp index of a day and of the one before it | once in 3 hours | 24 in 24 hours | 4096 bytes | 27036 |

The first and the last one of kp, by HTTPS to kp.gfz.de, port 443. All others differ from them in the two dates only. The answers: GFZ Helmholtz Centre for Geosciences, CC BY 4.0.

    GET /app/json/?start=2026-12-23T00:00:00Z&end=2026-12-24T23:59:59Z&index=Kp HTTP/1.1
    Host: kp.gfz.de
    Accept-Encoding: identity
    Connection: close

    GET /app/json/?start=2100-12-30T00:00:00Z&end=2100-12-31T23:59:59Z&index=Kp HTTP/1.1
    Host: kp.gfz.de
    Accept-Encoding: identity
    Connection: close

<!-- That is all of it. -->

- **151 bytes**, every one of them: these four lines, each with CR and LF behind it, and an empty
  one.
- **Two days**, since just after midnight there is nothing yet of the new one.
- **Not a word about who asks**: no version, no system, no language, and not the program's name.
  There is no cookie, and nothing that a server has sent goes back to it: whatever a server chooses
  could be a mark by which it knows somebody again.
- **`Accept-Encoding: identity`**: the answer is short, and what is not packed cannot be a bomb.
- **`Connection: close`**: one question, one answer.
- **No clock leads anywhere else.** Before 24 December 2026, when this was written, and after the
  year 2100 there is no request.

## What others see

If it asks:

- **Who is asked** sees the internet address of whoever asks, when, and from the way in which the
  connection is made roughly which system that is. Every program that asks for something shows this.
- **The hours at which a machine is on**, to the one who is asked, as long as its address stays the same: there are
  eight questions a day while the program runs, or a few more, and none while it does not. From a phone it is more
  than that: the hours at which somebody looks at Atlas, for it asks at no others.
- **The day** says something of a machine whose clock is wrong by days, or by minutes around
  midnight: its requests are not like those of the others, and can be told apart as long as the
  clock stays wrong. From a clock that is right a server learns nothing that its own does not say.
- **Who watches the line** sees the name of the server, when, and how much. The name stands in the
  first bytes of the connection, before anything is secret, and also if the clock is so far off that
  no certificate is valid and nothing is asked after that. Not what is asked for.
- **Who turns names into addresses** for this machine (DNS: mostly the provider, or whom the user
  has chosen) is asked for `kp.gfz.de` by the system, and learns that name and when. So may those who
  are asked in turn, up to the ones who keep the names of `gfz.de`. That is at each attempt, also if
  nobody is reached after it or there is no such name any more: at most 24 times in 24 hours, and in the
  long run twelve times a day, for as long as the program is used, should that name be given up one day.
- **Nobody is asked about the server's certificate**, neither whether it was taken back nor for a part that the server
  did not send. Whoever is asked, mostly the one who issued it, would learn that this machine wants to talk to its
  owner. So the system is told not to (`SecTrustSetNetworkFetchAllowed`), and the tests look whether it still knows that
  at the moment when it judges. The price: a certificate that was taken back may be taken for a good one until the list
  has it that the system fetches for itself, for all programs and whether this one runs or not. Android asks nobody
  either, [if the package forbids one thing](#what-android-does-otherwise).
- **A mark that comes back** would be a ticket with which a connection can go on from an earlier one
  (TLS has that to be faster): the server knows by it who has asked before, whatever address they
  have by now. There is none here: every connection begins from nothing.
- **Where the user is, what they look at, and what else they have switched on is in no request.**

## The connection

`Https` in `crates/atlas_live/src/wire.rs` is the only place in the program from which something is sent to somebody. It
gets an `Ask`, and hands the name of the server and the text to [`atlas_sys::https`](sys.md#a-question-by-https).
`rules.rs` holds that nobody else calls this, that what is handed over comes from the `Ask`, and that nobody else has
the system's functions for a connection. That is the one of a Mac. [On a phone](#on-a-phone-java) it is
`atlas_sys::java::https`, and all of this holds as well. What `Wire` in `crates/atlas_live/src/lib.rs` promises, and
what looks at it (`tests/e2e/tests/wire.rs`):

| what is promised | how it is seen |
|---|---|
| the text and nothing else | the server has the 151 bytes; on the line there is one record as long as that, and else only what a connection takes |
| to nobody but the server: a certificate for its name, valid now, by an authority that the system knows, or not a byte | servers with another name, a certificate that is over, an unknown authority and one that is not shown get nothing of it, by TLS 1.3 and 1.2 |
| secret enough | a server that speaks nothing newer than TLS 1.1 gets nothing |
| each question by itself | three in a row: three connections, one after the other, and in what is said openly no ticket, no key and no session from before, and nothing that is sent early |
| nobody leads it elsewhere | "it has moved to this address" comes back as it is, and nobody comes to that address; nor to a proxy that the environment names |
| one time for all of it | a server that says nothing at all, one that says nothing after the question, and one that sends a byte now and then |
| whoever does not want to know any more waits for nobody | it ends, and the line is closed |
| whom nobody wants to ask any more nobody looks for | it is so before the question has begun: the system does not even hear the server's name |
| what is not wanted any more is not sent | whoever asks is held up until the server is there, and by then nobody wants to know: it gets no question |
| an answer that breaks off is none | what came is handed on, and the gate says that it is not whole |
| whether the server may have the question | it has it, and then the line fails in six ways that otherwise mean that there is no connection |
| what is over stays over | "waiting", and right after it the server is there: it gets no question |
| nobody on the line can end the program | more and more comes, byte after byte, while what came before the end is copied |

**The servers are on the same machine**, and nobody else gets to them: a small program that is made for these
tests lets the system answer by HTTPS (Network.framework), at 127.0.0.1 and nowhere else, with certificates
made anew for each run by the system's `openssl`. Each time a server runs, `lsof` is asked where it listens.
It takes its key into its own memory (`kSecImportToMemoryOnly`, since macOS 15), and a fence keeps it from every
keychain. (The keys of a run lie as files in `target/e2e-artifacts`, and stay there. They open nothing: no system
knows who has signed for them.) On an older Mac these tests say what nobody has looked at. (`openssl` could be the
server as well, but it listens at all addresses that the machine has.) In front of it is a program of ours that keeps
every byte. The one that speaks nothing newer than TLS 1.1 is all ours, and says no more than its greeting, for the
system's does not go back that far.

**Whoever asks is behind a fence** (`sandbox-exec`) that lets nothing out of this machine, and asks nobody
unless the system refuses to begin a connection to port 443 of an address that belongs to nobody. A small
library that is put into the program leads it to the server here, and lets the certificate be judged as if
our authority were a known one. (Where a test puts a bad fence, it leads whoever tries it to a closed port,
so that nothing gets out there either.) The program itself knows nothing of this (`tests/e2e/src/near.rs`).

What is said openly at the beginning of a connection has the name of the server in it, and whoever knows
how Apple's library greets can tell that this is a Mac.

### On a phone: Java

Only Java has a connection by HTTPS on Android, and there is none in any of our programs. So it is asked for one through
the functions that it has for [those that are not written in it](sys.md#java):
`crates/atlas_sys/src/java/connection.rs`. All of this is behind the feature `internet`, and without it not a word of it
is in the program. **With it a program asks by Java, or it asks nobody**, also on a Mac, which has a way of its own: the
phones that are played run on one, and a test in which such a phone has lost its Java would ask the real server.

**It is a socket, and nothing above one.** What programs for Android use mostly
([`HttpsURLConnection`](https://developer.android.com/reference/javax/net/ssl/HttpsURLConnection)) adds lines of its
own, one of them with the kind of phone, goes wherever an answer sends it, and keeps the connection for the next
question. To a socket one hands the 151 bytes, and these go out. What is said to Java, and what would be so if it were
not:

| said for each question | without it |
|---|---|
| `SSLContext.getInstance("TLS")`, and `init` with nothing of ours | the one that all of a program share [goes on from an earlier connection](https://android.googlesource.com/platform/external/conscrypt/+/refs/heads/android10-release/common/src/main/java/org/conscrypt/ClientSessionContext.java). A new one knows of none, and [asks for no ticket](https://android.googlesource.com/platform/external/conscrypt/+/refs/heads/android10-release/common/src/main/java/org/conscrypt/NativeSsl.java) |
| `setEndpointIdentificationAlgorithm("HTTPS")` | **a good certificate is good for any name.** Who has one for a server of their own could be this one |
| `setProtocols`: TLS 1.3 and 1.2 | Android 10 would speak 1.1 and 1.0 as well |
| `new Socket(Proxy.NO_PROXY)` | it goes by whatever proxy Java was told of, and that one learns whom it is for |
| `getAllByName`, and then no more than four addresses, each for a part of the time | there is no limit for the first, and none for how many there are |

**There is a limit for all of it together, and Java has none.** To learn the address of a server may take as long as it
likes, and [in the middle of a handshake it begins to count
anew](https://android.googlesource.com/platform/external/conscrypt/+/refs/heads/android10-release/common/src/jni/main/cpp/conscrypt/native_crypto.cc)
with every piece that comes: a server that sends a byte now and then would keep it for as long as it wants. So there are
two threads. One does what may take long (`atlas-asks`). The other one, which has asked, sleeps beside it until there is
an answer, or the time is over, or nobody wants to know any more. Then it ends what Java waits for, and goes. The first
one hears the end, closes everything, and ends as well. Should Java refuse to end it, there is a limit for a server that
says nothing, a second longer than all the rest.

**It ends that by `shutdownInput`, and not by `close`.** On its way to a server a socket can be closed by another
thread. After that something else is on top of it, for what is secret, and neither of the two is closed by the one who
goes:

- The one below: the one on top writes to it by its number, and by then the next file of the program may have that.
- The one on top: it has things to say to the server before it closes, and locks that whoever waits in it may have
  ([Android's](https://android.googlesource.com/platform/external/conscrypt/+/refs/heads/main/common/src/main/java/org/conscrypt/ConscryptEngineSocket.java)
  as well as [the one of a Mac's
  Java](https://github.com/openjdk/jdk17u/blob/master/src/java.base/share/classes/sun/security/ssl/SSLSocketImpl.java)).
  How long that takes is up to whoever has made it, and another version has another one. The Java 17 of the Mac that
  tests this is quick: in 40 tries, with servers that said nothing, or a byte now and then, the one who asked was back
  within 100 ms, as he is without that. On an Android nobody has tried it, and nobody has promised it.

So Java is told that nothing more is to be heard from the one below. That takes no time and leaves the number as it is,
and whoever waits for the server hears that there is nothing more. If somebody changes this back a test notices it:
`e2e_internet_whoever_goes_waits_for_nobody`, on the phone that is played, which lets nobody close what another thread
is in. A clock beside a real Java does not notice it, since that one is quick. (The bugs that are planted for that:
`wire_java_closes_what_is_below` and `wire_java_closes_what_is_on_top`.)

**The question waits for a word.** The one who has asked gives it, once the server has shown who it is and if somebody
still wants to know. So "nothing was sent" is true whenever it is said.

What of it is tried, and where:

- **By a phone that is played** (`crates/atlas_window/tests/internet.rs`), with a Java that is as strict as Android is
  when it looks for mistakes, and that does what Android does: a good certificate is good for any name there, and the
  versions are those of Android 10. It refuses each of the 95 steps of a question once, by throwing something, by
  giving nothing, and by throwing something again when it is asked what that was. Every time there is a reason and no
  answer, at once and not when the time is over, "nothing was sent" is said only if that is so, the connection is
  closed, and everything that was got is given back. An answer is told before the connection is closed, however long
  that takes. The one who asks goes while Java waits for the address, for the server, for its certificate or for its
  answer, or just when all is ready: he is told at once, and the other thread ends as well. If nobody wants to know it
  when it begins there is no other thread, and Java is asked for nothing, above all not for the server's address. No
  other thread closes a socket that somebody uses.
- **By a real Java** (`tests/e2e/tests/internet_wire.rs`), the one of the machine that tests, begun in the program that
  asks and told to be strict with it (`-Xcheck:jni`): if it says anything by itself, the test fails. The servers are
  [those from above](#the-connection), and so is the fence. The rows of the table are looked at again, but for four.
  That a question which nobody wants any more is not sent, and that "nothing was sent" is said only if that is so, the
  phone that is played looks at. The last two are about what only a Mac's system does. That Java is told of our
  authority and of the server's address by options that every Java has. What is sent openly names the server, has no
  ticket, no key and no session from before, and nothing that is sent early. A proxy that this Java is told of hears
  nothing. Without a Mac, or without a Java on it, the tests say what nobody has looked at.
- `xtask abi` compares each class, each method and what it takes and gives with [those of
  Android](debug.md#without-any-java-of-our-own), and `rules.rs` holds which ones there are, and what of ours is handed
  to them: the name of the server, and the text.

#### What Android does otherwise

These are from its sources, for no phone has asked anybody yet.

- **A proxy that the phone was told of is not used.** On a Mac it is. Where nobody gets out without one, there is no
  answer.
- **An authority that the owner of the phone has added is not believed.** Programs for Android 7 and later [believe only
  those that came with it](https://developer.android.com/privacy-and-security/security-config), unless they say
  otherwise.
- **Android 10 to 13 do not know the newest authority behind `kp.gfz.de`**, "HARICA TLS ECC Root CA 2021":
  [14](https://android.googlesource.com/platform/system/ca-certificates/+/refs/heads/android14-release/files/) was the
  first that came with it. They know the one from 2015 that has signed for it, and the server sends that along. (It was
  looked at once, on 26 December 2026, and nothing was asked.) So they get an answer for as long as the server does so,
  and until 31 August 2029, when that signature is over. Without it the page says of the server that it does not show a
  good certificate.
- **About the certificate** nobody is asked as a rule. A server may show what its authority said of it lately, and
  Android wants to see that. If it is no good, Android 10 to 13 look for a list of those that were taken back, at an
  address that is in the certificate, and without anything being secret on that way. (Since 14 it is [told not
  to](https://android.googlesource.com/platform/external/conscrypt/+/refs/heads/android14-release/common/src/main/java/org/conscrypt/TrustManagerImpl.java).)
  But a program that is made for Android 9 or later may not have connections of that kind, unless it says so, and ours
  are made for 16. So nobody is asked there either. (An authority may name no other kind of address there.) The
  package with the connection says it all the same (`android:usesCleartextTraffic="false"`), and `xtask apk` looks
  whether it does. (For programs that are made for the API levels from 38 on [that line will count no
  more](https://developer.android.com/guide/topics/manifest/application-element), and it takes another one.)
- **Whoever sees the first bytes** can tell that this is an Android, from the way in which its library
  ([Conscrypt](https://github.com/google/conscrypt)) greets. Neither the phone nor the program is named.
- **The program may be kept from the internet** by the phone or by its owner. Java says that by throwing something else,
  and so does the program: `this phone does not let the program ask anybody`. Whether there is no connection or no such
  name Java does not say.

## On show: `atlas --live kp`

The northern lights in the picture are as strong as they are now: as the newest number says, for the
moment that is shown.

- **What was measured counts, whatever else was said.** `--aurora 5` or `--kp FILE` beside it is what
  is shown as long as there is no number: before the first answer, if nobody answers, and once the
  last number is more than nine hours old. Without either it is Kp 3, as usual. In which order the options stand
  does not matter. That is so because whoever says both wants to see the real lights, and can say here what is to
  be shown without them.
- **The lights off, and nobody is asked**: `--no-aurora`, or the key `N` in the window. On again, it goes
  on with what is on the disk.
- **In a window** nothing waits for the answer. The number from the last time is there at once, if it still
  counts, and so is the first one that comes. Every one after that glides in over 30 seconds. (Whoever
  turns time back or forward sees the lights of that moment, as far as the last answer has them.)
- **A single picture** (`--out`, `--measure`) waits for the answer, 35 seconds at most. An answer has 30.
- **For a moment that is more than two days away** (`--time`) nobody is asked: no answer has a number for it.
- **Who has measured it** is said wherever the number is, as the licence asks for: in the title of the
  window as long as the lights are in sight, `Kp 4.33, 06:00 to 09:00 UTC, GFZ (CC BY 4.0)`, and in a line

      kp               4.33, for the three hours from 06:00 UTC on (GFZ Helmholtz Centre for Geosciences, CC BY 4.0)

  each time that there is a new one. Those are the hours that it was measured for, and a newer one may not be there yet.
- **If there is no number** the same places say what is drawn instead: `Kp 3.00, not measured` in the title, and

      kp               3.00, which nobody has measured

  If something is wrong, a line says that, for instance `--live kp: kp.gfz.de: nobody answers, or the connection was cut`.
  So it is too if the lights come on again and nobody can be asked any more, since the folder is gone: the number that was known
  before is not on show then, and is not named.
- **A number out of a file** (`--kp`) somebody has measured as well, and the same places say so, with `--live kp` and without it. In
  the title there is `from a file` behind it.
- **A picture in a file** has the number, its hours and who has measured it as its copyright, a text that programs that show
  pictures know. If nobody has measured it there is no such text.
- `--measure` says what was asked, and what came of it:

      live kp          asked 1, answered 1, failed 0, refused 0, not sent 0, 151 bytes out, 626 in; the
      last answer is of 0:00 h ago

## On a phone: a switch

Whoever has taken [the package that can use the internet](android.md#the-one-that-can-use-the-internet) has turned
nothing on by that. **It asks nobody until somebody has tapped a switch in it.** What people see there, and what they
are told before, is [a page of its own](internet.md). What is behind it is `Lights` in `crates/atlas_app/src/live.rs`:

- **On** (`turn(true)`): somebody may be asked from the next picture on, and **not before a second has gone by**.
  Until then nothing is written down either, so a tap by mistake can be taken back, and nobody was asked. (It says all
  that time that somebody is asked just now, and not for how much longer it can be taken back.) That it is on is kept,
  and every later start goes by it.
- **Off** (`turn(false)`): nobody is asked any more, and a question that is on its way is given up at once: what was
  not sent yet is not sent. If it had not begun yet, nobody is looked for either: that is looked at before the disk
  is, right before the question is written down, and once more before Java hears of it. The next picture has the
  lights as strong as usual again. That is kept as well.
- **`state()`** says all that there is to see of it: whether it is on, whether the lights are, whether a question is on
  its way, the number with its hours, when somebody was asked last, and in a few words what is wrong. It reads no file,
  waits for nobody and takes no memory, so a page may look at it for each picture.

**What is kept of it is what somebody has agreed to**, word for word: who is asked, how often, and for what. It is the
file `kp.on`:

    kp.gfz.de may be asked, at most 24 times in 24 hours:
    GET /app/json/?start=2026-12-23T00:00:00Z&end=2026-12-24T23:59:59Z&index=Kp HTTP/1.1
    Host: kp.gfz.de
    Accept-Encoding: identity
    Connection: close

It is on only if there is this and nothing else, to the last byte. So a file that is missing or damaged, or that comes
from somewhere else, means off. **A newer package goes by what an older one has kept**, as long as these words are the
same. Should one ask somebody else, for something else, or more often, then nobody has agreed to that, and it begins
with off again. (The days are those of the very first question. They are not what somebody agrees to, but in this way
one text says all of it.) To turn it off takes the file away. That needs no room, so it can be done on a phone that is
full. Either way the disk knows of it when the tap has been dealt with, so what was chosen before does not come back
if the battery gives out a moment later. (`--live kp` turns it on here as well, for that start: the program does not
remember it. [Android does](android.md#what-else-is-asked-of-the-system). It hands over the options that somebody has
typed with `adb` to every start, until others are typed or the phone is started anew. So after TURN OFF the next start
is on again.)

**If it is on and nobody will be asked, it is said why**: there is no folder for what has to be kept, or it takes
nothing; there is no thread; the moment that is shown is far away (`--time`). (If it could not even be kept that it is
on, only that is said, and why. Nobody is asked then either, for the same reason.) If only what somebody has chosen
could not be kept, it holds until the program ends, and that is said with the reason. After "off" the next start finds
that it is on, since nothing there says otherwise. **All the same it asks nobody as long as that folder takes
nothing**, for before anybody is asked that has to be written down in there. While it is off nothing else can be wrong
but this.

**A program that measures itself asks nobody** (`--measure`), whatever somebody has tapped: it has no page that says
whose a number is, and two measurements would not be of the same picture. Whoever wants that types `--live kp` beside
it.

**Tapping brings nobody more questions.** What counts is who was asked, and not who has tapped: that stands on the
disk, and goes on whether it is on or off. Off and on again it is as if [the program had been started
anew](#when-it-asks-atlas_live). (The debug package is another application, with a folder and a day of its own. Built
with the internet as well, and turned on in both, there are 24 for each of the two.)

**No question begins while the program is not on show**, that is, while it has no window, or before `onStart` and after
`onStop`. Whoever puts the phone away does not expect it to ask anybody, and nobody sees the lights then. The thread
looks at that first of all whenever it wakes. As long as it is so it reads nothing and writes nothing, and sleeps on.
When the program is on show again it is woken, and if a question was due by then it goes out at once.

**One that is on its way goes to its end**, within its 30 seconds, also if the program leaves the display meanwhile: it
is as good as sent, and whoever comes back sees what it has brought. Only `turn(false)` gives it up at once. Android may
see that otherwise, and may end the process, or [take the network from
it](https://developer.android.com/about/versions/15/behavior-changes-all) as Android 15 does, as soon as nobody sees the
program any more. Then that question has no answer. It counts all the same, for it was written down before it was sent,
and the next one goes out 15 minutes later at the earliest. Nothing else comes of it. If the process stood still and
wakes up after those 30 seconds, what was not sent by then is not sent any more.

**When somebody was asked last** comes from the disk, so it is known from the first picture on, also while it is off. If
nobody can say when that was, nothing is said: after a file was gone or damaged, and while the clock contradicts it.

## The answer

GFZ Potsdam makes the [Kp index](https://kp.gfz.de/en/): how much the Earth's magnetic field is
disturbed, a number from 0 to 9 in thirds for every three hours. The program draws [the
aurora](aurora.md) after it. `kp_index` in [the gate](gate.md#what-exists) reads the answer, and
`atlas --kp FILE` shows the aurora of one that somebody has fetched themselves, for instance by
opening the address above in a browser:

- The number is the one of the moment that is shown (`--time`, or now): the newest one whose three
  hours have begun. For three hours that have no number yet (`-1` or `null`) it is the one before.
- It counts for nine hours. After that the program does not show it, and says how old it is.
- `--measure` says which number it is, from when, and who made it. The licence ([CC BY
  4.0](https://kp.gfz.de/en/about-kp)) asks for that.

## When it asks (`atlas_live`)

Whoever starts it brings something that carries a request (`Wire`): the program
[the connection](#the-connection), and tests a function.

- **Once it is switched on (on a phone [a second later](#on-a-phone-a-switch)), and then whenever three hours are
  over.** Each number is for three hours. It is asked for a quarter of an hour after they are over at the earliest and
  an hour after at the latest, by chance, so that those who have the program do not all ask at the same minute. That
  is eight times a day.
- **A number may be there before its three hours are over.** In the first real answer one was: at
  08:29 in UTC it had one for the hours from 06:00 to 09:00. That is one answer, and whether it is
  always so is not known. Such a number is shown at once, and is asked for again when its hours are
  over, since it cannot have known them all. So a server that is early is asked eight times a day as
  well, and never more, and what it said first is on show for an hour at most after its hours are
  over. (Before, the program took such a number for the last word. It would have asked four times a
  day only, and shown it for up to seven hours.)
- **What is shown** is for hours that began seven hours ago at most, as long as the server answers
  and has its numbers in time.
- **The number is not there yet**: again after an hour and up to twelve minutes, until it is.
- **The question went out and there is no whole answer, or the status is 5xx or 429**: again after 15
  minutes, then 30, and so on up to six hours. So also if the answer is for another day than was asked for,
  or has no number in it: what is known already is shown for as long as it counts. A server that
  says for how many seconds it wants to be left alone (`Retry-After`, with 429 and 503) gets them,
  from its answer on, up to a day. If it says that in another way, with a date for instance, it gets
  a day.
- **There is an answer, and it cannot be read**, or its status says that this is not the place (301,
  404): the next one will hardly be another. Again after six hours, then twelve, and so on up to 30
  days, whether the program is started anew or not. One good answer, and that is forgotten.
- **Nothing was sent**, since this machine has no connection, nobody knows the name or answers, or the
  server does not show a good certificate: again after an hour and up to twelve minutes, each time. That
  is not counted as if the server had failed, and does not make up for it if it had. Whoever keeps the
  names may see it all the same ([above](#what-others-see)). Who comes back after hours without a
  connection may wait that long, or two hours if it was more than a day, for a number that changes every
  three hours.
- **At most 24 times in 24 hours, and twelve a day in the long run**, whatever the server does and
  whatever comes of it. That is a limit of its own. Every attempt uses up two hours of a day, which come
  back as time goes by, and in no other way. That is written down before anybody is asked, and nobody
  takes it back after. (Once it came back if nobody had been reached. Whether that was so rested on the
  number of an error, and with some of them the server had the question.)
- **An answer has 30 seconds**, and may have 4,096 bytes of content and 8,192 before that.
- **That it asks is written to the disk before it asks**, as if it had failed already. So a program that is started
  again and again, or that ends each time in the middle of asking, asks no more often than one that runs. **If the
  disk does not take it, nobody is asked.** If it takes that and not the answer, the answer is shown. Then nobody is
  asked again as long as the disk takes nothing. If it was only that one time, somebody is asked again after a quarter
  of an hour, for the disk knows of no answer, and that counts like every question. Nor is it written down if nobody
  wants to know any more by then. If the machine goes to sleep after it is written down, also while the server is
  looked for, the question does not go out when it wakes up: what was written down is too old by then. It is asked
  soon after.
- **If the disk has forgotten when somebody was asked, a day goes by without a question.** Whoever looks and finds
  the file gone, damaged, older than what he remembers, or newer and without what he remembers, writes that
  down at once, under the lock and after looking once more. It holds for him and for all other copies of the
  program. What he remembers is not put back, for others may have asked since. So a file that is
  damaged or taken away costs a day without a new number, and what is known is shown for as long as it counts.
- **If the file is there and cannot be read at the moment**, nobody is asked, and nothing is written. The
  program looks again within five minutes.
- **The very first start** is told from one that finds the file gone by `kp.lock`: whoever asks makes that first, and
  nobody takes it away. If it was not there, nobody was ever asked. (If two copies are started for the first time at
  the same moment, or if the first one ends or is switched off between the two, or the disk does not take what it
  writes, that costs a day as well.)
- **If the program runs twice, one of them asks** at a time, and the others see on the disk what
  came of it. All copies together ask no more often than one, but for a clock that somebody keeps setting.
- **A clock that was set back** makes nobody ask: what the disk says still holds. If the clock then
  stays before the time of the last question for a whole day, that time was the wrong one, and an
  hour later it goes on. So a clock that was set back once, or is behind now and then, brings no more
  questions, and it is not quiet for 40 years because a clock stood in 2066 once. **Setting it to and fro all day does
  bring more**: the step from one wrong time to another one counts as the whole day then. 48 hours back for 5 minutes, 3 hours back
  for 10, right for 15, and all of that again and again, were 48 or 49 questions in 24 hours in a trial.
- **Setting the clock forward brings more as well**: the program takes it that so much time has gone by. As long as the lights are
  on there are 15 minutes between two questions even so, by the clock that nobody can set. Switched off and on
  again, or started anew, it does not know that clock's time of the last question any more. So who sets the clock forward by hours
  again and again can have each copy that runs ask 96 times a day, and more if they do that as well.

**One thread does all of that**, with a stack of 256 KB, or of 1 MB where Java is asked. (There a second one is beside
it while a question is on its way, [for all that may take long](#on-a-phone-java).) It sleeps, and looks at the clock
and at the disk every five minutes, since the clock by which it sleeps stands still while the machine does. Whoever
draws pictures reads one number to see whether there is something new, and never waits for the thread, nor for a server:
what the disk has is there before anybody is asked. Switched off, nothing has to be waited for either: what still comes
is thrown away, and not kept, and the thread ends by itself.

`Told::line` is what `--measure` says, for instance

    asked 1, answered 0, failed 1, refused 0, not sent 0, 151 bytes out, 0 in; the last answer is
    of 7:00 h ago; kp.gfz.de: there was no whole answer in time

"Not sent" is how often nobody got the question, and then no bytes went out. (Bytes as they are in the
requests and answers. What makes them secret on their way is not counted, nor is what it takes to begin a
connection.)

### What is kept on the disk

Two files for each who is asked, which only the user may read (0600), in a folder that only the user may
look into (0700): `Library/Application Support/atlas-maps-app` in the user's own. It is made when somebody is asked for the
first time. That is one place for each user of the machine, wherever the program is started and lies. It is not
`Library/Caches`, which a Mac empties when its disk is full, nor a folder for what is temporary, nor one that is carried to
other machines, nor one that users share. If there is no such place nobody is asked. (`HOME` says where the user's folder is,
as for other programs. Whoever starts it with another one each time has it ask each time, as if the files were deleted.
If several machines have the user's folder over a network, it is one for all of them. Whether the lock holds there nobody has
tried.)

- `kp.kept`, 68 bytes and the answer, at most 4,164: when it was asked, when it may be asked again, when the answer was
  asked for, how much of the day is used up, since when the clock contradicts this, how often in a row nobody answered
  or the answer was of no use, the answer as it came, and a checksum. (Where a day has to go by, since nobody can say
  when somebody was asked, it has the moment when that was found in the place of the last question, and once more as the
  one since when there is a doubt. So nobody takes it for a question.) It is described in
  `crates/atlas_gate/src/kept.rs`. What is in it goes through the gate again, the answer through the same reader as when
  it came. It is written beside the old one, as `kp.kept.new`, and takes its place when the disk has it, so there is
  always a whole one.
- `kp.lock`, which is empty: whoever asks has it locked. That it is there says that somebody was asked before.

**On a phone** they lie in the program's own folder, which no other program can look into, and there in `no_backup`.
**So another phone does not begin to ask because this one did.** That the package forbids copies
(`android:allowBackup="false"`) is not enough for that: on the phones of some makers it [does not keep the files of a
program from being carried to the next phone](https://developer.android.com/about/versions/12/behavior-changes-12). What
lies in `no_backup` is [left out of every copy and of every
move](https://developer.android.com/identity/data/autobackup), whatever the package says. There is `kp.on` as well, [if
it is on](#on-a-phone-a-switch). When the program is taken from the phone all of this goes with it. If Android names no
folder nobody is asked: `HOME` is for a Mac, and nobody looks at it there.

**It tells when the program last ran** with this switched on, to whoever can read the user's files.
It stays when it is switched off: otherwise switching it off and on would ask again. It holds
nothing about the user or what they looked at.

### How it is switched off

On a Mac it is off unless somebody says `--live kp`, each time that the program starts: no file, no variable and
nothing that is left of an earlier start switches it on. (On a phone [somebody taps](#on-a-phone-a-switch), and that
is kept.) Off, there is no thread, no connection and no file, nobody is asked, not even for the address of the server,
and not one of the system's libraries more is loaded than for a program that has a window (which brings those for a
connection along). `crates/atlas_app/tests/live.rs` looks at all of that. In a window the key `N` switches it off with
the lights. Whoever switches it off while a question is on its way does not wait for it, and its answer is thrown
away. If it was not on its way yet nobody hears of it. The two files stay, and may be deleted: if both are, and no
copy of the program runs, it does not know any more when it asked, and asks at once when it is started the next time
with this option. So whoever deletes them before each start has it ask each time. (Whoever deletes only `kp.kept` has
it wait for a day.)

## What was decided before the first question

1. **One real answer, as a sample: there is one**, of 25 December 2026. It was fetched by hand, with
   the 151 bytes above and nothing else. The reader, which was written after a description before
   anybody here had seen an answer, took it as it is. Its form is in the tests of the gate, sign for
   sign, with numbers and days that are made up.
2. **The first connection**: that the program may ask `kp.gfz.de` once somebody has switched it on was
   decided on the same day: at most 24 questions a day, without a name, on a Mac first. The first
   question of the program itself will show what no test here can: what the way to the real server is
   like, and what the system does besides (whom it asks for the address, and whether for the certificate).

**That the program does not say its name** (`User-Agent`) stays so: the server answered somebody who
does not say it. What speaks for the name: whoever runs the server sees who asks if something goes
wrong with this program, and could write to those who make it instead of shutting everybody out.

## What it costs

- **Switched off, which it is without `--live` and `--kp`: nothing** while the program runs. No thread, no
  file, no memory, and the picture is the one from before.
- **Switched on: one thread** of ours, which sleeps, and those that the system makes for itself while there is a
  connection. A picture takes nothing more: it looks at one number, and nothing is allocated.
- **For a phone**: the library is larger by 83,000 bytes with the feature `internet`, [the
  page](internet.md#what-it-costs) among them, and without it nothing of this is in there. While a question is on its
  way there is one thread more, with 1 MB for its stack.
- **`atlas` is larger by 36 KB with `--live`**, whether it is used or not: its file grows in steps of 16 KB. 21,200
  bytes of it are machine code. What for is in [app.md](app.md#how-large-it-is).
- **For the requests and `--kp` it has 6,600 bytes of machine code more with it**, and 1,500 of constants and texts. Its
  file is larger by 48 bytes: it grows in steps of 16 KB. Where they are, by leaving out one after
  the other:

| | bytes |
|---|---:|
| `--kp FILE`: to read an answer with the Kp index, and what is said if there is no number in it for the moment that is shown | 5,000 |
| the requests, and what `--requests` prints | 1,300 |
| two more options, and one more line of `--measure` | 300 |

The reader has the most, because it is strict: it knows 14 ways in which an answer can be wrong,
says where, and checks each date against the calendar. All of this had 2,800 bytes more at first.
Every step of the reader handed on what was wrong to the one above it, 32 bytes each time; now it is
written down once. A list was read by a function made anew for each of the three. And looking for
the ends of lines, and printing numbers of 64 bits with a sign, brought functions of Rust's library
along that nothing else in the program needs. (The gate is compiled to be fast, for the land, and
Rust has no way to say something else for a part of a crate.)

`atlas_live` is compiled to be small, as all that runs seldom. That, and not using the function of Rust's
library that compares words in any case (2 KB, to be fast with long texts), saved 3,300 bytes.

## Tests

- `crates/atlas_gate/tests/every_request.rs`: every request against the list, whose days come from a
  calendar that counts one after the other; all days of 230 years, at five times of the day, and
  clocks that cannot be right; that none has a line more than the three. In `ask.rs` itself: that
  each of the 65,536 numbers has a text of the list.
- `crates/atlas_app/tests/requests.rs`: that this document has what the program prints; the picture
  for a file against the one for its number, who has measured it, and what is said of files that are wrong.
- `crates/atlas_gate/tests/kp.rs` and `http.rs`: [the readers](gate.md#how-it-is-judged) of what
  comes back. One answer in there has the form of the first real one.
- `crates/atlas_live/tests/rounds.rs`: when it asks, by a clock that the test sets, with servers that are functions. A
  year in which all goes well (eight questions a day, and the number that is shown is the right one); the same with
  servers that have a number early, always or now and then (eight a day as well, and how old what is shown may be at
  most); 100 days in which a server does whatever it likes and two copies of the program end and start at any time;
  100 days in which the clock is set back and forth; 200 starts in two hours; how long it waits after each kind of
  answer, with a new start each time; six copies that look at the same moment, a hundred times; answers that are late,
  for another day, or without a number; no connection for three days, or now and then, and how often it is tried then;
  a program that ends in the middle of every second question, and one that is switched off before it has begun, after
  each look at the disk, and while it writes; disks that keep nothing, or not the answer; files that are damaged,
  gone, or old ones again; two first starts at once; a machine that sleeps between writing down and asking.
- `crates/atlas_live/tests/copies.rs`: up to four copies that start and end at any moment, also in the middle of
  what they do with the disk, in worlds of 20 days, with a server that does whatever it likes. The
  disk is one of the test's own. Single calls to it fail, or all of them for hours; what is kept is taken away,
  damaged, or an old one again; the lock is taken away; the machine sleeps. Whatever of that happens, and also
  if all of it does, there are at most 24 questions in any 24 hours. (There cannot be more: each takes two hours of a
  day, so between the first and the last record of 25 there are 26 hours at least, and a question is on its way for
  half a minute at most.)
  It prints what it has seen. In 60 worlds of each kind: 24 questions in 24 hours at most, 12 a day if nothing is
  wrong with the disk, and also if only single calls fail or the lock is taken away; 8.2 a day with a good server;
  and about 3 a day if the disk forgets something every few days, since each time costs a day.
- `crates/atlas_live/tests/live.rs`: the thread, with a server that hangs.
- `crates/atlas_window/tests/internet.rs` and `tests/e2e/tests/internet_wire.rs`: [a phone's
  connection](#on-a-phone-java). They, and all whose names begin with `internet`, are built apart from the others, for
  they need the feature: `cargo test -p atlas_window --features internet --test internet` and `cargo test -p e2e
  --features internet --test internet_wire`.
- `crates/atlas_app/tests/internet_switch.rs`: [the switch](#on-a-phone-a-switch), on the phone that is played, with a
  program that is nothing but the lights: nobody is asked and nothing is written until somebody turns it on, nor if
  they turn it off within a second; eleven other things in the place of `kp.on`, and it is off; five ways of not being
  on show, with and without an earlier question; a question that is on its way when the program leaves, and when
  somebody turns it off, and fifty taps after that; a day that is used up; a disk that takes nothing, in this start
  and in the next; no folder, with a `HOME` that nobody may touch; a program that measures itself; an option for one
  start; that looking at it takes no memory. (`cargo test -p atlas_app --features internet,stand-in --test
  internet_switch`)
- `crates/atlas_live/tests/internet_rounds.rs`: the same for whoever asks, by a clock that the test sets. In twelve
  worlds of 20 days somebody taps, leaves and comes back at any time, and servers do what they like: 24 questions in
  24 hours at most, and when the last one was is said right all the time. A day on which nobody sees the program: the
  disk is not touched once. The second in which a tap can be taken back, also by the thread and the clock that goes
  on.
- `crates/atlas_android/tests/internet_lights.rs`: the whole program with this feature on that phone. It draws and asks
  nobody; once it was turned on in an earlier start it asks once, and has the number from the disk in the next one; and
  all of it with one finger.
- `crates/atlas_sys/tests/internet_keeps.rs`: whoever keeps what was chosen has waited until the disk knows of it, also
  that a file is gone, and says so if it does not.
- `crates/atlas_app/tests/live.rs`: the option, in the program that ships, with [servers on this
  machine](#the-connection): the whole way from the question to the picture, which is the one of
  `--aurora` with the same number; what is said; what is on the disk, and who may read it; that the
  next start knows the number without asking; no answer, no folder, a moment of long ago; that nothing
  is there without the option; in a window, that a new number glides in, the key, that no number is left when the folder is
  gone, and that it closes while a question is on its way.
- `crates/atlas_gate/tests/kept.rs` and `crates/atlas_sys/tests/{files,alone,unseen}.rs`: the file,
  how it takes the place of the old one, and the lock.
- `rules.rs`: no other file of the program has an address in it, the name of a server, or HTTP's
  name, and this one needs nothing of the others.

Planted bugs: `tests/mutants/ask_*`, `gate_kp_*`, `gate_http_*`, `gate_kept_*`, `live_*`, `wire_*`, `app_kp_*`,
`app_live_*`, `app_internet_*`, `window_internet_*` and `sys_internet_*`.

## Known flaws

- The one who asks and the one who answers in the tests are both the system's. If it does something wrong in the
  same way on both sides, no test here sees it. What is looked at is on the line between them.
- **No phone has asked anybody.** What Android's Java does is taken from its sources, and what a real one does from one
  that is not Android's: another library makes its connections secret. It would be seen on a phone, and nowhere before,
  if Android did something else there than it says.
- **One real answer has been seen, and no more.** It had a number everywhere, so how a missing one is
  written is still not known: [GFZ's description](https://kp.gfz.de/app/format/json.txt) does not say
  it, and [the text files](https://kp.gfz.de/app/format/Kp_ap.txt) have -1. (`-1` and `null` are let
  in.) The description calls the first part `metadata`, and the answer called it `meta`. Both are
  let in. An answer with something else in it is refused, and `Told::line` says where.
- When GFZ puts a number out is not known here, but for the one that was there half an hour before its
  hours were over. If it is mostly more than a quarter of an hour after that, some questions come too
  early, and there are more than eight a day. Nor is it known how much a first number still changes.
- Where a number is shown nothing says that it is an early one, only which hours it is for. Nor of which day they are. For one that was
  asked for that is clear, since it is less than nine hours old. One out of a file stays on show in a window, however far somebody
  turns the time.
- **What the program cannot know**, and so may ask too often: somebody deletes both files, or puts an older state of
  them back, and starts it after that. It takes that for the first start of all, and has a whole day to use up again:
  up to twelve questions more, each time. (Both files deleted twice, twelve hours apart, have brought 34 questions in 24
  hours in a trial. A copy that has been running all the time finds its own questions missing within five minutes, and
  then a day goes by for all. If it could never read them so far, it does not.) Or somebody takes away `kp.lock` in the
  few thousandths of a second between the moment when a copy has locked it and the one when it has written down its
  question, and starts another copy in that time.
- During the day that goes by after the disk has forgotten something, a program that is started says nothing of the
  reason, only that there is no number.
- **The lights know tenths of a number only** ([how they are packed](aurora.md)): 4.33 looks like 4.3, and what
  glides in does so in steps of a tenth. Each makes the lights 6 % brighter or fainter, and moves the edge of the
  oval by 23 km at midnight.
- On a Mac the program does not remember that somebody has switched it on. It has to be said each time.
- **Somebody may switch it off just while the question is written down**, which takes some thousandths of a second.
  Nobody is asked then, nor looked for. But two hours of the day are used up, and from then on the page says that
  somebody was asked at that time.
- "It asks when a new number is due", says the page of a phone, and now and then that is not so. If the disk has
  forgotten when somebody was asked, a day goes by first, and after an answer that nobody can read six hours to 30
  days. While an older number still counts nothing there says that, or in the second case nothing does once the
  program was started anew.
- If a phone keeps that it is on, and cannot say that it will last (its folder cannot be synced), the page says that
  it is not kept. All the same the next start may find it on.
- On a phone somebody may turn it off just when nothing can be kept. The page says so, and as long as it stays like that
  nobody is asked. If the folder takes something again before the next start, and nobody has tapped once more, that
  start asks.
- The list ends with the year 2100.
- **That nobody else in the program knows a server is found by looking at the texts in its source
  code**: for `://`, `HTTP/`, `Host:`, four numbers with points between them, and any word with a
  point in it that is not the name of a file of the program's own. A name that is put together out
  of pieces, or written as numbers, or an address of IPv6, is not found. Who wants to hide one can.
  What the program could do with it is in another list: the functions of the system that it has.
- That a proxy is used on a Mac if the user has told the system of one is not tested, since that is a setting of the
  whole machine. It is the system that does it, and nothing here says otherwise.
- Should the system have been told of a proxy that listens on this very machine, it would be inside of the
  tests' fence, and hear from two of them of an address that belongs to nobody and of a name that nobody has.
- The system may try more than one address of a server at the same time, and then there is more than one
  connection for a moment, of which one gets the question. On this machine there is only one address.
- Which names the system looks up, and what it may ask besides, has not been seen: behind the fence no
  name can be looked up. That nobody is asked about a certificate rests on what the system was told. A
  server of a test does name somebody who could be asked, and nobody comes, but nobody came either
  when the system was free to ask.
- A copy of the program that looks while another one asks shows the new number up to five minutes
  after that one.
- Whoever switches it off while a question is on its way, and on again, waits for 15 minutes for the
  next.
- On a Mac the disk may say that it has a file, and have it in a memory of its own. If the power
  fails in that moment, the program has forgotten one question.
- `atlas_live` knows one who is asked. A second one needs a second thread, or a loop in this one.
