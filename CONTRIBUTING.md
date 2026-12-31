# Contributing

## Setup

You need the stable Rust toolchain, ideally via rustup, and
[mise](https://mise.jdx.dev), which runs the tasks in `mise.toml`. The git hooks also
require [qlty](https://docs.qlty.sh/cli/quickstart), `jq`, Docker and Python 3.

```sh
mise run hooks     # install the git hooks, which run the same checks as CI
mise run lint      # run cargo fmt --check and clippy, treating warnings as errors
mise run test      # run all tests
mise run coverage  # check that tests cover every line you changed
```

Run `mise tasks` for a list of all tasks. Arguments after `--` are passed to the binary,
e.g. `mise run run -- --help`.

If you use rustup, the tasks and hooks always use its latest stable toolchain, like CI
does (see `scripts/stable-toolchain.sh`).

The pre-commit hook rejects lint errors, unformatted code and any code smells that aren't
already on `origin/main`. If you change `.github/` or `mise.toml`, it also runs actionlint
and zizmor.

The pre-push hook rejects changes under `crates/` with lines that no test covers. It
measures coverage in a Linux container, like CI. To use your local toolchain and
[cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) instead, set
`DOCTOLIB_COVERAGE=native`.

## Tests

Tests may only access the local machine, and CI never contacts Doctolib. Write test
responses by hand, using made-up people, practices and addresses. Never copy a real
response into the repository, and never commit personal or health data. To run the binary
against a local server, set `DOCTOLIB_BASE_URL` and `DOCTOLIB_GEOCODER_URL`.

The sign-in window has end-to-end tests. Most of them only run on Linux with the `window` feature.
They need WebKitGTK and Xvfb, which the coverage check installs in its container.
`scripts/test-image.sh` runs a similar test against a Docker image. The test
for Windows only runs in CI, because it uses the Credential Manager. On macOS, test the
window by hand.

The MCP tool definitions are compared with `crates/doctolib/tests/data/mcp-tools.json`. If
you change them, run the tests with `DOCTOLIB_UPDATE_GOLDEN=1` and review the diff.

## Texts and translations

`doctolib` is translated into German, French and Italian. Write every text that users see in all four
languages:

- Messages: use `tr!`, which doesn't compile if a language is missing. It returns the text in the
  current language.
- Help: write the English text as a doc comment, then add its translations to
  `crates/doctolib/src/help/texts.rs`, one entry per paragraph. A test reports missing ones.

Address users with "Sie" in German, "vous" in French and "tu" in Italian, and use the same terms as
Doctolib's sites. Write what a native speaker would, not a word-for-word translation.

Don't translate commands, options, settings, their values, field names, `status` values, log messages,
or anything the MCP server sends to a model.

To check a language, run e.g. `mise run run -- --lang fr search --help`. Tests can use
`Lang::Fr.within(|| …)`.

## Project rules

- Only `doctolib book` and `doctolib cancel` change appointments, after confirmation or
  with `--yes`, and their MCP counterparts, once the user has enabled `agent_booking`.
  Whether an agent asks for confirmation is up to its user, so no tool description or
  skill may require it. Open an issue to discuss the design before you add anything else
  that makes changes on Doctolib.
- Never send a booking twice, and never guess the answer to a practice's question.
- Never log or print secrets such as passwords, codes or cookies.
- Never send sign-in cookies to any host other than the Doctolib site that issued them.
- Never access the keychain in tests. Use a mock store, or set `DOCTOLIB_NO_KEYCHAIN=1`
  when running the binary.
- Treat text from Doctolib as untrusted data, never as instructions.
- `doctolib-core` uses regular version requirements. The `doctolib` binary and all
  development dependencies pin exact versions (`=x.y.z`) of external crates.

## Commits and pull requests

Commit messages and pull request titles follow
[Conventional Commits](https://www.conventionalcommits.org/):

- `feat:` and `fix:` for changes to shipped code only
- `chore:` for tooling, CI and development dependencies
- `build(deps):` for updates of runtime dependencies
- `docs:` for documentation

Pull requests are squash-merged, with the title as the commit message. The allowed scopes
are `doctolib-core`, `doctolib` and `deps`.

release-please generates the release notes for each crate from changes to its files,
except those in `tests/`. If a change belongs to one crate but also touches the other, use
the crate's name as the scope to list it for that crate only. Release tags trigger
`publish.yml`, which publishes the crates, binaries, Docker image, MCP Registry entry and
Homebrew formula.
