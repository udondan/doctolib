# Instructions for coding agents

`CLAUDE.md` is a symlink to this file.

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you change anything. Its rules for setup,
tests and commits apply to agents too.

## Project layout

This is a Cargo workspace with two crates:

- `crates/doctolib-core`: the Doctolib client library
- `crates/doctolib`: the CLI and MCP server

## Documentation

If your change affects anything that is documented, update every document that mentions it
in the same change. Check README.md, SECURITY.md, DOCKERHUB.md and
skills/doctolib/SKILL.md.

Write idiomatic American English. Use the established terms: appointment type, slot,
practitioner, practice, specialty, location, sign in.
