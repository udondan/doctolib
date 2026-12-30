# doctolib

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/udondan/doctolib/main/assets/banner-dark.webp">
  <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/udondan/doctolib/main/assets/banner-light.webp">
  <img alt="doctolib: unofficial CLI and MCP server" src="https://raw.githubusercontent.com/udondan/doctolib/main/assets/banner-dark.webp">
</picture>

[![Release](https://img.shields.io/github/v/release/udondan/doctolib?filter=doctolib-v*&label=release)](https://github.com/udondan/doctolib/releases/latest)
[![Docker](https://img.shields.io/docker/v/udondan/doctolib?sort=semver&label=docker)](https://hub.docker.com/r/udondan/doctolib)
[![udondan/doctolib MCP server](https://glama.ai/mcp/servers/udondan/doctolib/badges/score.svg)](https://glama.ai/mcp/servers/udondan/doctolib)
[![Test](https://github.com/udondan/doctolib/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/udondan/doctolib/actions/workflows/test.yml)
[![codecov](https://codecov.io/gh/udondan/doctolib/graph/badge.svg)](https://codecov.io/gh/udondan/doctolib)
[![Maintainability](https://qlty.sh/gh/udondan/projects/doctolib/maintainability.svg)](https://qlty.sh/gh/udondan/projects/doctolib)
[![License](https://img.shields.io/github/license/udondan/doctolib)](https://github.com/udondan/doctolib/blob/main/LICENSE)

Unofficial CLI and MCP server for Doctolib.

> [!NOTE]
> This project is not affiliated with, endorsed by or supported by Doctolib.
> The name only describes what the tool works with.

`doctolib` finds practitioners and practices and their free appointments,
in Germany, France and Italy, without a login. With a login, it lists, books and
cancels your own appointments in Germany.

## Installation

```sh
brew install udondan/software/doctolib   # macOS and Linux
cargo install doctolib                   # from source
docker pull udondan/doctolib             # see Docker below
```

The [releases](https://github.com/udondan/doctolib/releases) also have binaries
for Linux (x86_64, aarch64, static), macOS and Windows. `SHA256SUMS.txt` lists
their checksums and is signed with the GPG key `F111A9BDD62F384A`:

```sh
gpg --verify SHA256SUMS.txt.asc SHA256SUMS.txt
sha256sum --check --ignore-missing SHA256SUMS.txt
```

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
# the earliest free appointments of up to 20 dentists
doctolib earliest Zahnarzt "Frankfurt am Main" --check 20
```

`--country fr` and `--country it` search in France and Italy, and
`DOCTOLIB_COUNTRY` or a [setting](#settings) sets the country for all commands. Specialities are in the
language of the country:

```sh
doctolib --country fr search dentiste Lyon --sector contracted
doctolib --country it earliest dentista Milano
```

The address of a profile names its country, so `profile` and `slots` need no
option. In France, `--sector` keeps only practitioners in a sector of the health
insurance, like `contracted_1` (secteur 1); `--help` lists them. Results show the
sector, and the price if Doctolib names one, which is common in Italy.
`--insurance` works in Germany only.

`search` prints 20 results per page; `--page` shows the next ones and
`--telehealth` only video consultations. `--gender female` or `--gender male`, also
for `earliest`, keeps only practitioners of that gender. Doctolib does not filter by
it, so `search` shows those of the 20 on a page who fit, and practices and whom
Doctolib names no gender for are left out. The search cannot filter by the kind of
insurance; `profile` shows it for each kind of appointment.

`--radius 10` keeps only those within 10 km of the place, as the crow flies, also for
`earliest`. Results show the distance. For a town, it is measured from its center; an
address as the place is more precise.

`earliest` needs a request for each practitioner and checks 10 by default and at
most 50. It starts with everybody who has an appointment until tomorrow, then
those within 3 and 14 days, then the others, and says whether somebody it did not
check can have an earlier one. It looks at the kind of appointment that Doctolib
picks for the search, which is often a special one. `--reason Sprechstunde` looks at
the kinds with that word in their name instead, and can be repeated:

```sh
doctolib earliest Hautarzt "Frankfurt am Main" --reason Sprechstunde --reason Neupatient --new
```

In Germany, `--insurance public`
or `--insurance private` leaves out appointments that cannot be booked with that
insurance, which takes another request for each practitioner with a free one.
Many consultations are closed to new patients: `--new` leaves those out, also for
`slots`, and `profile` shows them.
Many kinds of appointments are only for some ages, which `profile` shows. `--age 6`, or
`--age 18m` for months, leaves out those that do not fit, for `slots` and `earliest`.
`--within 7` keeps only practitioners with an appointment in the next
7 days, also for `search`.
`--after 17:00`, `--before 12:00` and `--weekday mon,fri` keep only appointments when you
have time, for `slots` and `earliest`. `earliest` then shows the first one that fits for
each practitioner and looks at the next 60 days, which takes a few requests more. Doctolib
cannot search by time, so it checks practitioners in the order of the search.

`slots` and `earliest` name a substitute if somebody stands in for the practitioner at that
time. Some practices offer times only on request: these are marked, and the practice
confirms or declines them later. Request them on the website, `book` cannot.

`slots` lists 7 days, or up to 180 with `--days`, which takes about a second for each
15 days. Times are in the local time of the practice.

## Saved searches

When nothing fits now, somebody else may cancel. Save the search, and `check` tells what is
new since the last time:

```sh
doctolib watch add Hautarzt --reason Sprechstunde --new --after 16:00 --until 2027-02-15
doctolib watch add https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster --reason Kontrolle
doctolib watch                  # lists them
doctolib watch check            # searches once, and prints only new appointments
doctolib watch remove 1
```

`watch add` takes the options of `earliest`, or the address of a profile. The first check
prints everything it finds. An appointment that was gone and is free again counts as new.
For a search, it is the first appointment of each practitioner, if that is new or earlier
than before. It checks the 10 nearest who have one in the next 60 days, more with
`--check`.

`doctolib` does not run in the background. To check regularly, use cron or an agent; no
sign-in is needed. When nothing is new, the text output is empty, so cron sends no mail:

```crontab
*/30 8-20 * * * doctolib -o text watch check
```

A check of 10 practitioners needs about 12 to 25 requests of the 2000 per day that
`doctolib` sends at most, see [Output and limits](#output-and-limits). A profile needs about 5.

## Blocklist

Some practices come up in every search and never fit, like those that offer nothing for
your insurance. Hide them:

```sh
doctolib block https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster --note "self-payers only"
doctolib block                  # lists them
doctolib unblock https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster
```

`search` and `earliest` then leave the profile out in all its practices, and say how
many they hide. `earliest` spends no requests on it. `--no-block` includes blocked ones
for one command, and `profile`, `slots` and `book` still work for them. Blocking a
practice does not block the profiles of the practitioners who work there. The list is
the file `blocklist.toml` in `~/.config/doctolib`, or below `$XDG_CONFIG_HOME` or
`%APPDATA%`, and the MCP server uses it
too: its tools `doctolib_block`, `doctolib_unblock` and `doctolib_blocklist` change and
show it.

## Settings

Set once what you would otherwise repeat for every search:

```sh
doctolib config set insurance public
doctolib config set languages en,tr
doctolib config set place "Frankfurt am Main"
doctolib config                          # shows all, and where they come from
doctolib earliest Zahnarzt               # uses them
```

| Setting     | Values                       | Applies to                               |
| ----------- | ---------------------------- | ---------------------------------------- |
| `country`   | `de`, `fr`, `it`             | all commands                             |
| `insurance` | `public`, `private`          | `slots`, `earliest`, `book`, in Germany  |
| `languages` | codes like `en,tr`           | `search` and `earliest`                  |
| `place`     | a town, postal code, address | `search` and `earliest` without a place  |
| `radius`    | km, 1 to 100                 | `search` and `earliest`                  |
| `after`, `before` | a time like `17:00`    | `slots` and `earliest`                   |
| `weekdays`  | days like `mon,fri`          | `slots` and `earliest`                   |
| `sectors`   | like `contracted_1`          | `search` and `earliest`, in France       |
| `output`    | `text`, `json`, `yaml`       | the output of all commands               |
| `agent_login` | `on`, `off`                | [sign-in by agents](#let-agents-sign-in), on macOS |
| `agent_booking` | `on`, `off`              | [booking by agents](#let-agents-book-and-cancel) over MCP |

An option wins over an environment variable, and that over the settings.
`--no-config` ignores them for one command. `place` applies only in the country of
the settings. When settings change a search, text output says so on stderr, and
the MCP server, which uses the same settings, tells the model.

`doctolib config unset <setting>` removes one, and `doctolib config path` prints
where the file is: `~/.config/doctolib/config.toml`, or below `$XDG_CONFIG_HOME`
or `%APPDATA%`. `DOCTOLIB_CONFIG` names another file. It never has your sign-in.

## Output and limits

The output is text on a terminal and JSON otherwise; `-o text`, `-o json` and
`-o yaml` choose the format. Errors have a stable `status`, like `blocked`.

`doctolib` is considerate of Doctolib: all its processes together send at most
one request per second, 600 per hour and 2000 per day. When Doctolib refuses a
request, `doctolib` sends nothing for at least an hour. The times of the
requests are stored in `~/.local/state/doctolib` (`%LOCALAPPDATA%` on Windows).
Requests carry the User-Agent of a desktop browser, and no cookies except for
your own appointments.

Places are looked up with [Nominatim](https://nominatim.openstreetmap.org) of
OpenStreetMap, which gets only the text of the place. The places are stored next
to the times of the requests, so each is looked up once. Map data ©
[OpenStreetMap contributors](https://www.openstreetmap.org/copyright).

`-v` and `-vv` log the requests to stderr, without the search terms.

`doctolib completion --help` shows how to install the completion for bash, zsh,
fish, elvish and PowerShell.

## Your own appointments

For doctolib.de only.

```sh
doctolib login
doctolib appointments             # the upcoming ones
doctolib appointments --past      # only the past ones
doctolib appointments --for Mia   # only those of one person of the account
doctolib people                   # whom the account can book for
doctolib logout
```

With `-o ics`, `appointments` and `book` write a calendar file, for example for
Apple Calendar, Google Calendar or Outlook:

```sh
doctolib appointments -o ics > appointments.ics
doctolib appointments -o ics --discreet > appointments.ics   # only the times
```

The file names the practitioner, the patient and the reason. With `--discreet`, each
entry is just called "Appointment", for calendars that others can see. If Doctolib
does not say when an appointment ends, its entry takes 30 minutes.

On macOS, `doctolib login` asks for your email and password, opens a small window
with Doctolib's sign-in page and fills them in. If Doctolib sends you a code, it
asks for that too. If you save the email and password in the keychain, you need at
most a code next time. Leave the email empty to sign in manually in the window.
The window uses the web engine of macOS, so no browser is needed, and closes
automatically.

Doctolib sends an email about each new device, and asks it for a code. So that the window counts as the same
device next time, like a browser, `doctolib` keeps the window's Doctolib cookies in
the keychain, without those of the session.

Doctolib ends the sign-in when it is not used for a while, which can be less than
an hour, also in a browser. On macOS, `appointments`, `people`, `book` and `cancel` then sign
in again by themselves and go on, if you run them in a terminal. Elsewhere, and for
the MCP server, they fail with the status `login_required`: run `doctolib login`, or
[let agents sign in](#let-agents-sign-in).

On Linux and Windows, `doctolib login --from firefox` takes over the sign-in of
Firefox, which has to be open and signed in to Doctolib for half a minute. It
also works on macOS. With another browser, or in a remote shell, copy the cookie
and pass it on stdin; `doctolib login --help` shows how. Safari does not write
this cookie to the disk, and Chrome encrypts its cookies.

The cookie gives access to your account like a password. `doctolib` stores it in
the keychain of the system and sends it only to the identity service of
Doctolib. `doctolib logout` removes it from the keychain, but does not end the
session at Doctolib, which expires by itself. `doctolib logout --all` also removes the
email, the password and the cookies of the window.

Without a keychain, like in a container, pass the cookie in `DOCTOLIB_SESSION`.
It wins over the keychain, so when it has ended, replace or unset it, and restart
an MCP server that has it.
`DOCTOLIB_NO_KEYCHAIN=1` turns the keychain off.

### Let agents sign in

On macOS, an agent can sign in by itself when the session has expired. Run
`doctolib login` once and save the email and password, then allow it in a terminal:

```sh
doctolib config set agent_login on
```

The MCP server then signs in with the tool `doctolib_login`. An agent that uses the CLI
runs these commands:

```sh
doctolib login --agent          # signs in, or fails with the status code_required
doctolib login --code 123456    # goes on with the code from the email
```

The window stays hidden, unless Doctolib asks for something that only you can do, like
a captcha. The agent never sees the password. If Doctolib sends a code, the MCP client
asks you for it if it can; otherwise the agent asks you, or reads it from your email if
you gave it access to that.

### Book and cancel

```sh
doctolib slots https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster --reason Kontrolle
doctolib book https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster "2027-01-31 09:00" \
  --reason Kontrolle --insurance public
doctolib appointments
doctolib cancel "2027-01-31 09:00"
```

`book` reserves the time slot, shows the practice, the time, the patient and the
notices of the practice, and asks you to confirm. If you decline, the slot is released.
`--known` says that the patient has been there before, and `--for Mia` books for another
person of your account. If the practice requires an address and your account has none,
`book` asks for it, or takes it from `--address "Musterweg 1, 12345 Musterstadt"`.
`cancel` also shows the appointment and asks first. `--yes`
skips the question.

`book` never guesses: if the practice has questions, wants a referral or a
payment, or has to accept the appointment first, it books nothing and links to the
website. It sends a booking only once. If the answer gets lost, it looks at your
appointments, and if that does not tell, it fails with `outcome_unknown`: check
your appointments before you try again.

### Let agents book and cancel

The MCP server has the tools `doctolib_book` and `doctolib_cancel`. They do nothing
until you allow it in a terminal:

```sh
doctolib config set agent_booking on
```

Then they book and cancel right away. Whether an agent asks you first is up to your
instructions to it. With `preview`, both only show what they would do: `doctolib_book`
the appointment with the price and the notices of the practice, `doctolib_cancel` the
appointment and whether it is so late that the practice may charge a fee.

## MCP server

`doctolib mcp` serves the same functions as MCP tools on stdin and stdout:
`doctolib_earliest`, `doctolib_search`, `doctolib_profile`, `doctolib_slots`,
`doctolib_keywords` and, after `doctolib login`, `doctolib_appointments` and
`doctolib_people`.
`doctolib_login` signs in again if you [allow it](#let-agents-sign-in), and
`doctolib_book` and `doctolib_cancel` change your appointments if you
[allow that](#let-agents-book-and-cancel). Your
appointments are health data: the tool passes them to the model you use. For
Claude Code:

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

## Docker

The image runs `doctolib`; without a command it starts the MCP server. The
volume keeps the blocklist and the times of the requests, so that all containers share
them and the limits:

```sh
docker run --rm -i -v doctolib:/state udondan/doctolib
docker run --rm -v doctolib:/state udondan/doctolib earliest Zahnarzt Frankfurt
```

To use your settings in the container, mount the file and name it with
`-v ~/.config/doctolib/config.toml:/config.toml:ro -e DOCTOLIB_CONFIG=/config.toml`.

The image is signed with cosign by the release workflow:

```sh
cosign verify udondan/doctolib \
  --certificate-identity-regexp '^https://github.com/udondan/doctolib/' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

It is listed in the [MCP Registry](https://registry.modelcontextprotocol.io/) as
`io.github.udondan/doctolib`. For the Docker MCP Toolkit, `mise run docker`
builds it from source and adds
[docker-mcp.yml](https://github.com/udondan/doctolib/blob/main/docker-mcp.yml)
to the profile `doctolib`.

## Development

See [CONTRIBUTING.md](https://github.com/udondan/doctolib/blob/main/CONTRIBUTING.md).

## License

[Apache-2.0](https://github.com/udondan/doctolib/blob/main/LICENSE)
