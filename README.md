# doctolib

[![Test](https://github.com/udondan/doctolib/actions/workflows/test.yml/badge.svg)](https://github.com/udondan/doctolib/actions/workflows/test.yml)
[![License](https://img.shields.io/github/license/udondan/doctolib)](https://github.com/udondan/doctolib/blob/main/LICENSE)

Unofficial CLI and MCP server for Doctolib.

> [!NOTE]
> This project is not affiliated with, endorsed by or supported by Doctolib.
> The name only describes what the tool works with.

## Status

In development, not released yet. `doctolib` finds practitioners and practices
and their free appointments, without a login, as a CLI and as an MCP server. It
only reads. Planned for the first versions: your own appointments, with an
optional login.

Booking and cancelling are not part of these versions. Until they are
supported, results link to the booking page of the practice.

## Usage

```sh
# the specialities, practitioners and practices that fit a text
doctolib keywords Zahnarzt
# dentists in Frankfurt who speak English
doctolib search Zahnarzt "Frankfurt am Main" --language en
# the practices and the kinds of appointments of a profile
doctolib profile https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster
# its free appointments of one kind in the next two weeks
doctolib slots https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster \
  --reason Kontrolle --insurance public --days 14
# the earliest free appointments of the first 20 dentists
doctolib earliest Zahnarzt "Frankfurt am Main" --check 20
```

`search` prints 20 results per page; `--page` shows the next ones and
`--telehealth` only video consultations. The search cannot filter by the kind of
insurance; `profile` shows it for each kind of appointment.

`earliest` needs a request for each practitioner and so checks only the first
ones of the search, 10 by default and at most 50. The others can have earlier
appointments. It looks at the kind of appointment that Doctolib picks for the
search, which can be for one kind of insurance only; `slots` lists the others.
Times are in the local time of the practice.

The output is text on a terminal and JSON otherwise; `-o text`, `-o json` and
`-o yaml` choose the format. Errors have a stable `status`, like `blocked`.

`doctolib` is considerate of Doctolib: all its processes together send at most
one request per second, 600 per hour and 2000 per day. When Doctolib refuses a
request, `doctolib` sends nothing for at least an hour. The times of the
requests are stored in `~/.local/state/doctolib` (`%LOCALAPPDATA%` on Windows).
Requests carry the User-Agent of a desktop browser and no cookies.

Places are looked up with [Nominatim](https://nominatim.openstreetmap.org) of
OpenStreetMap, which gets only the text of the place. The places are stored next
to the times of the requests, so each is looked up once. Map data ©
[OpenStreetMap contributors](https://www.openstreetmap.org/copyright).

`-v` and `-vv` log the requests to stderr, without the search terms.

`doctolib completion --help` shows how to install the completion for bash, zsh,
fish, elvish and PowerShell.

## MCP server

`doctolib mcp` serves the same functions as MCP tools on stdin and stdout:
`doctolib_earliest`, `doctolib_search`, `doctolib_profile`, `doctolib_slots` and
`doctolib_keywords`. For Claude Code:

```sh
claude mcp add doctolib -- doctolib mcp
```

Other clients take a configuration like this:

```json
{
  "mcpServers": {
    "doctolib": { "command": "doctolib", "args": ["mcp"] }
  }
}
```

For agents that use the CLI instead, there is a
[skill](https://github.com/udondan/doctolib/blob/main/skills/doctolib/SKILL.md).

## Development

See [CONTRIBUTING.md](https://github.com/udondan/doctolib/blob/main/CONTRIBUTING.md).

## License

[Apache-2.0](https://github.com/udondan/doctolib/blob/main/LICENSE)
