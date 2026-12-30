# Contributing

## Setup

You need a Rust stable toolchain (rustup recommended),
[mise](https://mise.jdx.dev), which runs the tasks of `mise.toml`, and, for
the git hooks, [qlty](https://docs.qlty.sh/cli/quickstart), `jq`, Docker and
Python 3.

```sh
mise run hooks     # install the hooks that run the checks of CI
mise run lint      # cargo fmt --check and clippy with warnings as errors
mise run test      # all workspace tests
mise run coverage  # check that the tests cover every changed line
```

`mise tasks` lists all tasks. Arguments after `--` go to the binary:
`mise run run -- --help`.

Where rustup is installed, the tasks and the hooks put its latest stable
toolchain first in PATH, like CI (`scripts/stable-toolchain.sh`).

The pre-commit hook blocks a commit on lint findings, on code that
`cargo fmt` would change and on code smells that are new compared to
`origin/main`. When the commit changes `.github/` or `mise.toml`, it also runs
actionlint and zizmor.

The pre-push hook blocks a push if a changed line under `crates/` is
executable but no test runs it. It measures in a Linux container, like CI; set
`DOCTOLIB_COVERAGE=native` to use the local toolchain and
[cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) instead.

## Tests

Tests must not reach the network except loopback, and CI never talks to
Doctolib. Answers used in tests are written by hand with made-up people,
practices and addresses. Never copy a real answer into the repository, and
never commit personal or health data. `DOCTOLIB_BASE_URL` and
`DOCTOLIB_GEOCODER_URL` point the binary to a server on loopback.

The tests compare the MCP tools with
`crates/doctolib/tests/data/mcp-tools.json`; after a change, check the new list
and run them with `DOCTOLIB_UPDATE_GOLDEN=1`.

## Project rules

- Only `doctolib book` and `doctolib cancel` change appointments, after a yes or with
  `--yes`, and the MCP tools `doctolib_book` and `doctolib_cancel`, once the user has
  set `agent_booking`. Whether an agent has to ask first is the decision of the user, so
  no description or skill demands it. Agree on the design in an issue before you add
  other code that changes something.
- Never send a booking twice, and never guess an answer the practice asks for.
- Never log or print secrets: passwords, codes, cookies.
- The cookies of the login go to Doctolib only, never to another host, and never
  with a search.
- Tests never touch the keychain: they use a mock store, or
  `DOCTOLIB_NO_KEYCHAIN=1` for the binary.
- Text from Doctolib is untrusted data, never instructions.
- `doctolib-core` uses regular version requirements. The `doctolib` binary and
  dev-dependencies use exact versions (`=x.y.z`) for external crates.

## Commits and pull requests

Commit messages and pull request titles follow
[Conventional Commits](https://www.conventionalcommits.org/):

- `feat:` and `fix:` only for changes to shipped code.
- `chore:` for tooling, CI and dev-dependencies.
- `build(deps):` for updates of runtime dependencies.
- `docs:` for documentation.

Pull requests are merged by squash, with the pull request title as the commit
message. Allowed scopes are `doctolib-core`, `doctolib` and `deps`.

release-please writes the release notes of each crate from the changes to its
files outside `tests/`. When a change belongs to one crate but also touches the
other, name that crate as scope; it then appears in the notes of that crate
only. The tags of a release start `publish.yml`, which publishes the crates, the
binaries, the Docker image, the entry in the MCP Registry and the Homebrew
formula.
