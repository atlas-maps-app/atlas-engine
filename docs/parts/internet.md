# The page about the internet (`atlas_app::internet`)

There are two packages of Atlas for phones. One cannot go online: it has no permission for that, and none of what is on this page. The other
one can ask one server for one thing, [how strong the northern lights are](ask.md), **and asks nobody until somebody has turned it on.** This
page is about where that is done: what people see, and what they are told before.

All of it is behind the cargo feature `internet` of `atlas_app`, `atlas_android` and what is below them. No package enables it but the one
with internet.

## What people see

**Closed** it is a button in the upper left corner, 48 points wide and high, with two short rows. It is grey as long as nobody is asked, and
blue while somebody may be.

| the button says | when |
|---|---|
| Kp 3.0 usual | it is off, and the lights are as strong as usual |
| Kp 4.3 now | it is on, and that is what was measured last |
| Kp 3.0 asking | it is on, and an answer is on its way |
| Kp 3.0 no news | it is on, and there is no number so far, or none that is still true |
| lights off | the lights are not in the picture: then nobody is asked |

**Open** it is one page at the lower edge, or at the left one of a picture that lies, as high as its words and no larger. From top to bottom:

- **How it stands**, in one sentence: "It is off. Nobody is asked." Then the strength of the lights. If somebody has measured it: from when
  to when, who that was, the licence, and the address of the licence. Then on which day and when somebody was asked last, also if it is off
  by now. And what is wrong, if anything is.
- **What is to be known before**, under four words: *what* it is for, *who* is asked and how often at the most, what is *sent*, and what is *seen* by
  whoever is asked: the internet address, when, and roughly which system it is. (All of that, word for word, is in [ask.md](ask.md).)
- **One large button**: TURN ON, or TURN OFF. One tap is enough, and nobody asks once more whether that was meant. A cross closes the page.

It stays as somebody has set it, until they set it otherwise, also after the program has ended. If it cannot be kept that it is off, on
a phone whose memory is full or broken, the page says "It is off. Nobody is asked until a restart", and why it was not saved.

**The page promises nothing while something is wrong.** That somebody will be asked again by itself, or when a new number is due, is only there
as long as nothing is: what is wrong may be just that why nobody will be.

**Nobody can turn it on while a part of what is said before is out of sight.** The page takes smaller letters, or more of the picture than
a half, before it leaves out a row of that. Once it is on, only how it stands has to be in sight, and the rest can be reached with a
finger. That is tested at 26 sizes, from a phone with 360 x 640 points to a tablet, a folded phone and one whose letters somebody has made as large as they get.

**The large button never moves**, whatever stands above it. A page that says more grows upwards, or has less room at its end: how large its
letters are and how wide it is follow from the most that it may ever have to say.

**The number is never there without whose it is**, for the licence (CC BY 4.0) asks for that. The small button has room for the number alone, and leads to the rest.

## What it is made of

The same as [the debug panel](panel.md), and nothing is there twice: the grid of characters and the program that draws it
(`atlas_engine/panel`), where it lies, off the corners and above the bar of the system, its buttons, the fingers that belong to it, and when
there is a picture for it (`atlas_app/src/fly/sheet.rs`). All of that is behind `atlas_app/panel`, which `debug` and `internet` enable. Its own are the words
(`fly/internet.rs`) and the page (`fly/internet/page.rs`).

At rest nothing is drawn for it, open or closed: twice a second it looks whether something on it would be another character, and only then
there is a picture. While the program measures itself (`--measure`) it is not there.

**The debug package can have the internet as well.** Then there is the debug panel and no button beside it: PARTS has a switch for it, and NOW says
how it stands, in the same words, at its end: on a phone that lies the page has to be moved for that.

### What it costs

In bytes of the library for a phone, on 2026-12-25:

| | the library |
|---|---:|
| the package for everybody | 656,192 |
| the one with the internet | 752,264 |
| the debug package | 788,048 |
| the debug package with the internet | 846,040 |

All four are without the names of functions, which only the debug package keeps. Of the 96,072 bytes that the second one has more some 54,000 are for
[whoever asks](ask.md#what-it-costs): the connection, the thread, what is kept, and the switch. Most of the others are the grid of characters and what draws it.
The debug package has that already, and there the page itself is some 3,800 bytes. The package for everybody is as large as before.

## How it is tested

```sh
cargo test -p atlas_app --features internet,e2e/internet --test internet_page
cargo test -p atlas_android --features internet,e2e/internet --test internet_page
cargo test -p atlas_app -p atlas_android --features atlas_app/internet,atlas_app/debug,atlas_android/internet,atlas_android/debug,e2e/internet,e2e/debug --test both_on_the_panel
```

- **Without a phone**: every way in which it can stand, 96 of them, at 26 sizes. Each word of what is to be known before is above the
  button that turns it on, in the same picture. Nothing is cut off, no address is broken in two, and no button is smaller than 48 points. What
  it tells is compared with the list of questions: who, how often, and that two questions differ in two dates and in nothing else.
- **On a phone that is played** somebody reads it out of the picture and taps where the words are, in all four turns, with one to four
  pixels to a point: it is off at the first start, opening and closing it changes nothing, one tap turns it on and one more off again. A
  finger that began on the page never moves the globe, one that began on the map presses nothing, one that leaves the button on the
  side to change its mind has not pressed it, and nor has one that Android takes away, for a stroke that goes home.
- That it is absent where it should be, and that no other feature brings it along, is a rule (`tests/e2e/tests/rules.rs`).

## Known flaws

- A screen reader finds nothing on it: the letters are part of the picture. Whoever cannot see them can neither read it nor turn it on. The same holds for all of Atlas on phones.
- It is in English, in letters of its own without accents.
- It says who is asked and what they see. It does not say that whoever turns names into addresses for the phone learns `kp.gfz.de` as well, nor who else can see that.
  [ask.md](ask.md#what-others-see) does.
- No phone has shown it yet.
