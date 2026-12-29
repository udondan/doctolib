# doctolib

[![Test](https://github.com/udondan/doctolib/actions/workflows/test.yml/badge.svg)](https://github.com/udondan/doctolib/actions/workflows/test.yml)
[![License](https://img.shields.io/github/license/udondan/doctolib)](https://github.com/udondan/doctolib/blob/main/LICENSE)

Unofficial CLI and MCP server for Doctolib.

> [!NOTE]
> This project is not affiliated with, endorsed by or supported by Doctolib.
> The name only describes what the tool works with.

## Status

In development, not released yet. So far, `doctolib keywords` finds the
specialities, practitioners and practices that fit a text. Planned for the first
versions, all read-only:

- search practitioners at a place and their earliest free appointments, without a
  login
- list your own appointments, with an optional login
- the same as MCP tools, with `doctolib mcp`

Booking and cancelling are not part of these versions. Until they are
supported, results link to the booking page of the practice.

## Usage

```sh
doctolib keywords Zahnarzt
```

The output is text on a terminal and JSON otherwise; `-o text`, `-o json` and
`-o yaml` choose the format. Errors have a stable `status`, like `blocked`.

`doctolib` is considerate of Doctolib: all its processes together send at most
one request per second, 600 per hour and 2000 per day. When Doctolib refuses a
request, `doctolib` sends nothing for at least an hour. The times of the
requests are stored in `~/.local/state/doctolib` (`%LOCALAPPDATA%` on Windows).
Requests carry the User-Agent of a desktop browser and no cookies.

`-v` and `-vv` log the requests to stderr, without the search terms.

## Development

See [CONTRIBUTING.md](https://github.com/udondan/doctolib/blob/main/CONTRIBUTING.md).

## License

[Apache-2.0](https://github.com/udondan/doctolib/blob/main/LICENSE)
