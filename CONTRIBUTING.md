# Contributing

Thanks for your interest in contributing.

## Ground rules

- Open an issue to discuss substantial changes before sending a pull request, so
  we can agree on the approach.
- Keep pull requests focused: one logical change per PR, with a clear
  description of what it does and why.
- Match the style and conventions of the surrounding code.

## Finding your way around the code

Start with **`docs/architecture/guides/DEVELOPER-GUIDE.md`**. Its *File
Organization* section maps every area of `src/`, and two things there will save
you time if you read them before writing anything:

- a **window is two halves** — `src/shell/views/<name>/` decides, `src/shell/dom/<name>.rs`
  renders and decides nothing. Add one, add both. The guide has a walkthrough.
- the files directly under `src/` are grouped by **filename prefix**
  (`feed_*`, `peer_*`, `window_*`, …) rather than by directory. For new code,
  prefer adding a directory over extending a prefix.

The SDK this application is built on lives in a different repository
(`entity-core-rust`); the guide says what belongs where.

## Developer Certificate of Origin (sign-off)

This project uses the [Developer Certificate of Origin](https://developercertificate.org/)
(DCO) instead of a CLA. By signing off on a commit you certify that you wrote the
patch or otherwise have the right to submit it under the project's
[LICENSE](LICENSE).

Sign off every commit by adding a `Signed-off-by` line — `git commit -s` does this
for you:

```
Signed-off-by: Your Name <you@example.com>
```

Use your real name and a reachable email. Pull requests whose commits are not
signed off cannot be merged.

## Reporting bugs

Open an issue with a minimal reproduction, the version you are on, and what you
expected versus what happened. For security issues, follow
[SECURITY.md](SECURITY.md) instead — do not open a public issue.
