# What the program may ask of others (`atlas_gate::ask`, `atlas_live`)

**So far the program sends nothing.** It has no function of the net in it. This part says what it
may send once it can: every request that there will ever be, word for word. `atlas --requests`
prints the same. It will be off unless somebody switches it on.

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

Once it asks:

- **Who is asked** sees the internet address of whoever asks, when, and from the way in which the
  connection is made roughly which system that is. Every program that asks for something shows this.
- **The hours at which a machine is on**, to the one who is asked, as long as its address stays the
  same: there are eight questions a day while the program runs, or a few more, and none while it
  does not.
- **The day** says something of a machine whose clock is wrong by days, or by minutes around
  midnight: its requests are not like those of the others, and can be told apart as long as the
  clock stays wrong. From a clock that is right a server learns nothing that its own does not say.
- **Who watches the line** sees the name of the server, when, and how much. The name stands in the
  first bytes of the connection, before anything is secret, and also if the clock is so far off that
  no certificate is valid and nothing is asked after that. Not what is asked for.
- **Who turns names into addresses** for this machine (DNS: mostly the provider, or whom the user
  has chosen) is asked for `kp.gfz.de` by the system, and learns that name and when.
- **Whether the system asks somebody if a certificate was taken back** is not known for certain. It
  may: that a check of a certificate can go to the net for this is in Apple's `SecTrust.h`, but not
  when. Whoever is asked, mostly the one who issued the certificate, learns that this machine wants
  to talk to its owner. The [published
  source](https://github.com/apple-oss-distributions/Security/blob/main/trust/trustd/SecRevocationServer.c)
  of the service that does it asks only in special cases, for instance if the list of such
  certificates that the system fetches for itself says that there is something. That was read and
  not measured, and the source need not be that of the system in use. It can be forbidden: with
  `kSecRevocationNetworkAccessDisabled` nothing is fetched for a check, says `SecPolicy.h`. Then a
  certificate that was taken back may be taken for a good one until the system's own list has it.
  For Android nobody has looked yet.
- **A mark that comes back** would be a ticket with which a connection can go on from an earlier one
  (TLS has that to be faster): the server knows by it who has asked before, whatever address they
  have by now. There is none here: every connection begins from nothing. `Wire` in
  `crates/atlas_live/src/lib.rs` demands that of whoever will make it, and also that nothing is sent
  before the server has shown its certificate, that no answer leads anywhere else, that nothing is
  kept, that there is no proxy unless the user has told the system of one, and that not one line is
  added to the text. Once there is a connection a test has to read what really leaves the machine.
- **Where the user is, what they look at, and what else they have switched on is in no request.**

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

This is written and tested, and the program does not use it yet: it has no connection, and there is
no option that switches it on. Whoever starts it brings something that carries a request (`Wire`);
so far only tests have that, and theirs are functions.

- **Once it is switched on, and then whenever three hours are over.** Each number is for three hours.
  It is asked for a quarter of an hour after they are over at the earliest and an hour after at the
  latest, by chance, so that those who have the program do not all ask at the same minute. That is
  eight times a day.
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
- **Nobody answers, the connection was cut, or the status is 5xx or 429**: again after 15 minutes,
  then 30, and so on up to six hours. So also if the answer is for another day than was asked for,
  or has no number in it: what is known already is shown for as long as it counts. A server that
  says for how many seconds it wants to be left alone (`Retry-After`, with 429 and 503) gets them,
  from its answer on, up to a day. If it says that in another way, with a date for instance, it gets
  a day.
- **There is an answer, and it cannot be read**, or its status says that this is not the place (301,
  404): the next one will hardly be another. Again after six hours, then twelve, and so on up to 30
  days, whether the program is started anew or not. One good answer, and that is forgotten.
- **This machine has no connection**: again after 15 minutes, each time. The server knows nothing of
  it, and so it counts neither as a failure nor as a question.
- **At most 24 times in 24 hours, and twelve a day in the long run**, whatever the server does. That
  is a limit of its own. Every question uses up two hours of a day, which come back as time goes by.
- **An answer has 30 seconds**, and may have 4,096 bytes of content and 8,192 before that.
- **That it asks is written to the disk before it asks**, as if it had failed already. So a program
  that is started again and again, or that ends each time in the middle of asking, asks no more
  often than one that runs. **If the disk does not take it, nobody is asked.** If it takes that and
  not the answer, the answer is shown, and nobody is asked again because of it.
- **If the program runs twice, one of them asks** at a time, and the others see on the disk what
  came of it.
- **A clock that was set back** makes nobody ask: what the disk says still holds. If the clock then
  stays before the time of the last question for a whole day, that time was the wrong one, and an
  hour later it goes on. So neither does setting the clock bring more questions, nor is it quiet for
  40 years because a clock stood in 2066 once. One that was set forward does not make it ask twice
  within 15 minutes, by the clock that nobody can set.

**One thread does all of that**, with a stack of 256 KB. It sleeps, and looks at the clock and at
the disk every five minutes, since the clock by which it sleeps stands still while the machine does.
Whoever draws pictures reads one number to see whether there is something new, and never waits for
the thread, nor for a server: what the disk has is there before anybody is asked. Switched off,
nothing has to be waited for either: what still comes is thrown away, and not kept, and the thread
ends by itself.

`Told::line` is what `--measure` will say, for instance

    asked 1, answered 0, failed 1, refused 0, offline 0, 151 bytes out, 0 in; the last answer is of
    7:00 h ago; kp.gfz.de: nobody answers

(Bytes as they are in the requests and answers. What makes them secret on their way is not counted.)

### What is kept on the disk

Two files for each who is asked, which only the user may read (0600):

- `kp.kept`, 68 bytes and the answer, at most 4,164: when it was asked, when it may be asked again,
  when the answer was asked for, how much of the day is used up, since when the clock contradicts
  this, how often in a row nobody answered or the answer was of no use, the answer as it came, and a
  checksum. It is described in `crates/atlas_gate/src/kept.rs`. What is in it goes through the gate
  again, the answer through the same reader as when it came. A file that is damaged is as good as
  none. It is written beside the old one, as `kp.kept.new`, and takes its place when the disk has
  it, so there is always a whole one.
- `kp.lock`, which is empty: whoever asks has it locked.

**It tells when the program last ran** with this switched on, to whoever can read the user's files.
It stays when it is switched off: otherwise switching it off and on would ask again. It holds
nothing about the user or what they looked at.

### How it is switched off

It is off unless somebody switches it on. Off, there is no thread, no connection and no file, and
nobody is asked, not even for the address of the server. Whoever switches it off while a question is
on its way does not wait for it, and its answer is thrown away. The two files stay, and may be
deleted: then the program does not know any more when it asked, and asks once when it is switched
on.

## What has to be decided before the first question

1. **One real answer, as a sample: there is one**, of 25 December 2026. It was fetched by hand, with
   the 151 bytes above and nothing else. The reader, which was written after a description before
   anybody here had seen an answer, took it as it is. Its form is in the tests of the gate, sign for
   sign, with numbers and days that are made up.
2. **The first connection**: that the program may ask `kp.gfz.de` once somebody has switched it on was
   decided on the same day: at most 24 questions a day, without a name, on a Mac first. The first
   question of the program itself will show what nothing here can: whether the way to the server is as
   demanded above, and what the system does besides (whom it asks for the address, and whether for
   the certificate).

**That the program does not say its name** (`User-Agent`) stays so: the server answered somebody who
does not say it. What speaks for the name: whoever runs the server sees who asks if something goes
wrong with this program, and could write to those who make it instead of shutting everybody out.

## What it costs

- **Switched off, which it is unless `--kp` is given: nothing.** No thread, no file, no memory, and
  the picture is the one from before.
- **`atlas` has 6,600 bytes of machine code more with it**, and 1,500 of constants and texts. Its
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

**What asks (`atlas_live`) is not in `atlas` yet**, and adds not one byte to it. Built into it for a
trial, with a file in the place of a server, it brought 15,300 bytes of machine code, among them the
reader for HTTP, what is kept, and what is told of it; the connection will come on top of that. That
is two steps of 16 KB: the file had 369,504 bytes, more than [the limit](app.md#how-large-it-is) of
350,000. Who builds it in has to raise that, and say so. It is compiled to be small, as all that
runs seldom. That, and not using the function of Rust's library that compares words in any case (2
KB, to be fast with long texts), saved 3,300.

## Tests

- `crates/atlas_gate/tests/every_request.rs`: every request against the list, whose days come from a
  calendar that counts one after the other; all days of 230 years, at five times of the day, and
  clocks that cannot be right; that none has a line more than the three. In `ask.rs` itself: that
  each of the 65,536 numbers has a text of the list.
- `crates/atlas_app/tests/requests.rs`: that this document has what the program prints; the picture
  for a file against the one for its number, and what is said of files that are wrong.
- `crates/atlas_gate/tests/kp.rs` and `http.rs`: [the readers](gate.md#how-it-is-judged) of what
  comes back. One answer in there has the form of the first real one.
- `crates/atlas_live/tests/rounds.rs`: when it asks, by a clock that the test sets, with servers
  that are functions. A year in which all goes well (eight questions a day, and the number that is
  shown is the right one); the same with servers that have a number early, always or now and then
  (eight a day as well, and how old what is shown may be at most); 100 days in which a server does
  whatever it likes and two copies of the program end and start at any time; 100 days in which the
  clock is set back and forth; 200 starts in two hours; how long it waits after each kind of answer,
  with a new start each time; six copies that look at the same moment, a hundred times; answers that
  are late, for another day, or without a number; no connection for three days; disks that keep
  nothing, or not the answer; files that are damaged.
- `crates/atlas_live/tests/live.rs`: the thread, with a server that hangs.
- `crates/atlas_gate/tests/kept.rs` and `crates/atlas_sys/tests/{files,alone,unseen}.rs`: the file,
  how it takes the place of the old one, and the lock.
- `rules.rs`: no other file of the program has an address in it, the name of a server, or HTTP's
  name, and this one needs nothing of the others.

Planted bugs: `tests/mutants/ask_*`, `gate_kp_*`, `gate_http_*`, `gate_kept_*`, `live_*` and
`app_kp_*`.

## Known flaws

- **One real answer has been seen, and no more.** It had a number everywhere, so how a missing one is
  written is still not known: [GFZ's description](https://kp.gfz.de/app/format/json.txt) does not say
  it, and [the text files](https://kp.gfz.de/app/format/Kp_ap.txt) have -1. (`-1` and `null` are let
  in.) The description calls the first part `metadata`, and the answer called it `meta`. Both are
  let in. An answer with something else in it is refused, and `Told::line` says where.
- When GFZ puts a number out is not known here, but for the one that was there half an hour before its
  hours were over. If it is mostly more than a quarter of an hour after that, some questions come too
  early, and there are more than eight a day. Nor is it known how much a first number still changes.
- Where a number is shown nothing says that its hours are not over yet, only when they began.
- The list ends with the year 2100.
- **That nobody else in the program knows a server is found by looking at the texts in its source
  code**: for `://`, `HTTP/`, `Host:`, four numbers with points between them, and any word with a
  point in it that is not the name of a file of the program's own. A name that is put together out
  of pieces, or written as numbers, or an address of IPv6, is not found. Who wants to hide one can.
  What the program could do with it is in another list: the functions of the system that it has.
- What `Wire` demands is in words so far: there is no connection, and so nothing that could be
  tested.
- A copy of the program that looks while another one asks shows the new number up to five minutes
  after that one.
- Whoever switches it off while a question is on its way, and on again, waits for 15 minutes for the
  next.
- On a Mac the disk may say that it has a file, and have it in a memory of its own. If the power
  fails in that moment, the program has forgotten one question.
- `atlas_live` knows one who is asked. A second one needs a second thread, or a loop in this one.
