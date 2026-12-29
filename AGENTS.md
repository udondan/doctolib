# Notes for coding agents

Instructions for coding agents. `CLAUDE.md` is a symlink to this file.

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you change anything: its rules for setup, tests and commits apply to agents too.

## Layout

Cargo workspace:

- `crates/doctolib-core`: the client for Doctolib.
- `crates/doctolib`: the binary (CLI and MCP server).

## Documentation

When a change touches what the docs describe, update every document that
describes it in the same change: README.md and SECURITY.md.
