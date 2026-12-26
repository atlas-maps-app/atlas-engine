# Security

If you have found a way to do harm with this program, please tell us in private first, and not in an issue: on the
page [Security](https://github.com/atlas-maps-app/atlas-engine/security) of this repository, with "Report a
vulnerability". GitHub asks you to sign in for that. Such a report is not public.

What helps most is something that shows it: a file, an answer of a server or a few steps, with the version or the
commit and the device. If you have none of that, write all the same.

## What counts

Above all what comes in and what goes out. The program promises something about both:

- **Nothing that comes in may do harm.** The files of maps, whatever is downloaded, and what a server answers all go
  through [one part](docs/parts/gate.md), which lets in only what is expected. If a file or an answer makes the
  program crash or hang, or read or write where it should not, or take more memory than the limit that is stated for
  it, that is a hole.
- **Nothing goes out that nobody has asked for.** Whom the program may ask, what and how often stands in
  [ask.md](docs/parts/ask.md). A question to anybody else is a hole, and so is one that says who you are, or one more
  than there may be.
- **What you install is what was published.** That goes for the packages, for the [workflow](docs/RELEASES.md) that
  makes them, and for the key that they are signed with.

Each part's document ends with its known flaws, so somebody may know of it already.

## What happens then

It is mended in the next release, with a test that stays, and not in the ones that are out: nobody changes those. The
text of that release says what was wrong, and who has found it, if you want that.
