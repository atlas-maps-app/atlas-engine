# Mutants: proof that the tests have teeth

A test that passes proves little unless it would fail when the code is wrong.
Each file here describes one deliberate defect (a *mutant*) and names the
tests that must notice it. `cargo run -p xtask -- mutants` applies every
mutant to a copy of the repository in a temporary directory outside it (the
working tree is never written to) and fails if any of them survives.
`mutants land_,gpu_mask` takes only those with one of these in their names, and
`mutants 2/4` every fourth from the second on: four such shares at the same time do the
work of one run. On another system than a Mac those are left out by name that only a Mac can judge.

The first independent review found eight defects that the suite of the time
did not notice. Those eight, the holes found since, and one mutant for each
new guard live here, so the same hole cannot open twice. Like tests, mutants
are never deleted.

## File format

One mutant per file, `tests/mutants/<area>_<what_is_broken>.mutant`:

```
# What the defect is and why the suite must notice it. One or more lines.
file: shaders/globe.frag
killed-by: -p e2e --test atmosphere_reference
--- find
ground *= lit ? extinction(to_sun) : vec3(0.0);
--- replace
ground *= lit ? vec3(1.0) : vec3(0.0);
--- end
```

- `file`: path from the repository root of the one file the mutant changes.
- `killed-by`: arguments for `cargo test`. The run must *fail in a test*
  (not fail to compile) for the mutant to count as killed. Name the narrowest
  target that kills it (a test binary, optionally a test name filter after
  it), so the suite stays fast.
  `killed-by: ships -p ends` lets those tests start the program of that package
  as it ships: it is built in release first, and `ATLAS_PROGRAMS` names its folder.
- `find`: text that occurs **exactly once** in the file, compared byte for
  byte, may span lines. A mutant whose text is not found once is stale and is
  an error: update it together with the code it mutates.
- `replace`: what to put there.

A mutant of a file under `shaders/` makes the runner regenerate the SPIR-V in
the scratch copy before testing.

## Rules

- A mutant must be a defect a person could plausibly introduce (a wrong
  constant, a dropped term, a flipped sign, a skipped check), not noise.
- A mutant that cannot be killed without weakening honesty (for example it
  changes nothing observable) does not belong here; say so in the part's
  "Known flaws" instead.
- When a review or a bug shows a defect the suite missed: first add the
  mutant (it survives), then the test that kills it.
