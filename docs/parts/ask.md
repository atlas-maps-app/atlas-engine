# What the program may ask of others (`atlas_ask`)

**So far the program sends nothing.** It has no function of the net in it. This part says what it
may send once it can: every request that there will ever be, word for word. `atlas --requests`
prints the same.

- **A request is a value of a type that cannot say anything else.** An `Ask` comes out of a function
  that takes a clock, and uses the day of it. No function takes a text, a place or another number.
- **So all of them can be written out.** A test does that, and compares each with a list that
  somebody has read: `crates/atlas_ask/tests/asks.txt`. Who changes what leaves the program changes
  that file.
- **The crate depends on nothing**, not even on others of the engine, and has no `unsafe`. Who wants
  to know what can leave the program reads its 140 lines.

## All of it

<!-- What `atlas --requests` prints. -->

| name | who is asked | for what | how often | how much is let in | different requests |
|---|---|---|---|---:|---:|
| kp | kp.gfz.de | the Kp index of a day and of the one before it | once in 60 minutes, after a failure in 15 | 4096 bytes | 27036 |

The first and the last one of kp, by HTTPS to kp.gfz.de, port 443. Its answers: GFZ Helmholtz Centre for Geosciences, CC BY 4.0.

    GET /app/json/?start=2026-12-23T00:00:00Z&end=2026-12-24T23:59:59Z&index=Kp HTTP/1.1
    Host: kp.gfz.de
    User-Agent: atlas-maps-app
    Accept-Encoding: identity
    Connection: close

    GET /app/json/?start=2100-12-30T00:00:00Z&end=2100-12-31T23:59:59Z&index=Kp HTTP/1.1
    Host: kp.gfz.de
    User-Agent: atlas-maps-app
    Accept-Encoding: identity
    Connection: close

<!-- That is all of it. -->

Of the others the two days are different, and nothing else.

- **Two days**, since just after midnight there is nothing yet of the new one.
- **No version, no system, no language**: `User-Agent` is the program's name, the same for
  everybody. There is no cookie, and nothing that a server has sent goes back to it: whatever a
  server chooses could be a mark by which it knows somebody again.
- **`Accept-Encoding: identity`**: the answer is short, and what is not packed cannot be a bomb.
- **`Connection: close`**: one question, one answer.
- **No clock leads anywhere else.** Before 24 December 2026, when this was written, and after the
  year 2100 there is no request.

## What others see

Once it asks:

- **Who is asked** sees the internet address of whoever asks, when, and from the way in which the
  connection is made roughly which system that is. Every program that asks for something shows this.
- **The day** says something of a machine whose clock is wrong by days: its requests are not like
  those of the others, and can be told apart as long as the clock stays wrong. (If it is far off
  nothing will be sent, since no certificate is valid then.) From a clock that is right a server
  learns nothing that its own does not say.
- **Who watches the line** sees the name of the server, when, and how much. Not what is asked for.
- **Who turns names into addresses** for this machine (DNS: mostly the provider, or whom the user
  has chosen) is asked for `kp.gfz.de` by the system, and learns that name and when.
- **What the system asks on its own is not known yet.** It decides whether a certificate is good,
  and may ask somebody whether it was taken back. No text of ours is in that, but somebody may learn
  from it that this server was asked. It has to be measured before the first real request, and
  written down here.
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

- **Once it is switched on, and then every hour, plus up to a fifth of that by chance.** So those
  who have the program do not all ask at the same minute.
- **Nobody answers, the connection was cut, or the status is 5xx or 429**: again after 15 minutes,
  then 30, and so on up to six hours. A server that says for how many seconds it wants to be left
  alone (`Retry-After`, with 429 and 503) gets them, up to a day.
- **There is an answer, and it cannot be read**, or its status says that this is not the place (301,
  404): the next one will hardly be another. Once more after six hours, and then not before the
  program starts again.
- **At most 24 times in a day**, whatever the server does. That is a limit of its own, and holds if
  every second answer fails.
- **That it asks is written to the disk before it asks**, as if it had failed already, and read
  again to see whether it is there. So a program that is started again and again, or that ends each
  time in the middle of asking, asks no more often than one that runs. **If the disk does not keep
  it, nobody is asked.** Two copies of the program that run at the same time know of each other in
  this way.
- **A clock that was set back** counts as if somebody had been asked right now: neither at once nor
  never again. One that was set forward does not make it ask twice within 15 minutes, by the clock
  that nobody can set.

**One thread does all of that**, with a stack of 256 KB. It sleeps, and looks at the clock every
five minutes, since the clock by which it sleeps stands still while the machine does. Whoever draws
pictures reads one number to see whether there is something new, and never waits for the thread, nor
for a server. Switched off, nothing has to be waited for either: what still comes is thrown away,
and not kept, and the thread ends by itself.

`Told::line` is what `--measure` will say, for instance

    asked 1, answered 0, failed 1, refused 0, 179 bytes out, 0 in; the last answer came 7:00 h ago;
    kp.gfz.de: nobody is there

(Bytes as they are in the requests and answers. What makes them secret on their way is not counted.)

### What is kept on the disk

One file for each who is asked, `kp.kept` for this one: when it was asked, when it may be asked
again, when the answer came, how often it was asked that day and failed in a row, the answer as it
came, and a checksum. It is described in `crates/atlas_gate/src/kept.rs`. What is in it goes through
the gate again, the answer through the same reader as when it came. A file that is damaged is as
good as none.

**It tells when the program last ran** with this switched on, to whoever can read the user's files.
It stays when it is switched off: otherwise switching it off and on would ask again. It holds
nothing about the user or what they looked at.

## What it costs

- **Switched off, which it is unless `--kp` is given: nothing.** No thread, no file, no memory, and
  the picture is the one from before.
- **`atlas` has 6,800 bytes of machine code more with it**, and 1,500 of constants and texts. Its
  file is as large as before, but for 48 bytes: it grows in steps of 16 KB. Where they are:

| | bytes |
|---|---:|
| to read an answer with the Kp index | 3,700 |
| `--kp FILE`: the number for the moment that is shown, and what is said if there is none | 1,200 |
| the requests, and what `--requests` prints | 1,100 |
| two more options, one more line of `--measure`, and what the compiler does with all of it | 800 |

The reader has the most, because it is strict: it knows 14 ways in which an answer can be wrong,
says where, and checks each date against the calendar. All of this had 2,800 bytes more at first.
Every step of the reader handed on what was wrong to the one above it, 32 bytes each time; now it is
written down once. A list was read by a function made anew for each of the three. And looking for
the ends of lines, and printing numbers of 64 bits with a sign, brought functions of Rust's library
along that nothing else in the program needs. (The gate is compiled to be fast, for the land, and
Rust has no way to say something else for a part of a crate.)

**What asks (`atlas_live`) is not in `atlas` yet**, and adds not one byte to it. Built into it for a
trial, with a file in the place of a server, it brought 11,400 bytes of machine code, the reader for
HTTP and what is told of it among them; the connection will come on top of that. It is compiled to
be small, as all that runs seldom. That, and not using the function of Rust's library that compares
words in any case (2 KB, to be fast with long texts), saved 3,300.

## Tests

- `crates/atlas_ask/tests/every_request.rs`: every request against the list, whose days come from a
  calendar that counts one after the other; all days of 230 years, at five times of the day, and
  clocks that cannot be right; that none has a line more than the four.
- `crates/atlas_app/tests/requests.rs`: that this document has what the program prints; the picture
  for a file against the one for its number, and what is said of files that are wrong.
- `crates/atlas_gate/tests/kp.rs` and `http.rs`: [the readers](gate.md#how-it-is-judged) of what
  comes back.
- `crates/atlas_live/tests/rounds.rs`: when it asks, by a clock that the test sets, with servers
  that are functions. A year in which all goes well (at most 24 questions a day, and the number that
  is shown is the right one); 300 days in which a server does whatever it likes and two copies of
  the program end and start at any time; 200 starts in two hours; how long it waits after each kind
  of answer; clocks that are set back; disks that keep nothing; files that are damaged.
- `crates/atlas_live/tests/live.rs`: the thread, with a server that hangs.
- `crates/atlas_gate/tests/kept.rs`: the file.
- `rules.rs`: no other crate has an address or the name of a server in it, and this one depends on
  nothing.

Planted bugs: `tests/mutants/ask_*`, `gate_kp_*`, `gate_http_*`, `gate_kept_*`, `live_*` and
`app_kp_*`.

## Known flaws

- **Nobody has seen a real answer yet.** The reader was written after [GFZ's
  description](https://kp.gfz.de/app/format/json.txt). That does not say how a missing number is
  written ([the text files](https://kp.gfz.de/app/format/Kp_ap.txt) have -1), nor that there is
  nothing else in an answer. It calls the first part `metadata`; `meta` is let in, too, because the
  author remembers it so, which nobody has checked. One day has 359 bytes, says the server: an
  answer as in the tests has that if its numbers have 4 characters on average, so it may well be
  right. But the first real one may be refused.
- How late GFZ puts a number out is not known here.
- The list ends with the year 2100.
- That nobody else in the program has a server's name in it is found by looking at texts in its
  source code for what looks like one. Who wants to hide one can.
- Two copies of the program that look at the disk in the same millisecond both ask.
- Whoever switches it off while a question is on its way, and on again, waits for 15 minutes for the
  next.
- Whoever empties the system's cache folder makes the program forget when it asked. Then it asks
  once.
- `atlas_live` knows one who is asked. A second one needs a second thread, or a loop in this one.
