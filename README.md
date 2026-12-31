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

Find doctors and available appointments on [Doctolib](https://www.doctolib.de) from your
terminal, or let an AI agent do it for you via MCP.

> [!NOTE]
> This is an unofficial project. It is not affiliated with, endorsed by or supported by
> Doctolib. The name only refers to the service it works with.

- **Find the earliest appointment** near you. Filter by insurance, distance, language, age,
  appointment type and the times that suit you.
- **No account needed.** Search in Germany, France and Italy without signing in.
- **Get in on cancellations.** Save a search and see only what's new since your last check.
- **Manage your own appointments.** View, book and cancel them for yourself and your family,
  and export them to your calendar.
- **Download your documents**, such as prescriptions and invoices.
- **Made for agents and scripts.** The MCP server has 19 tools, and every command can print
  JSON. Agents can only book appointments or read documents if you allow it.

```console
$ doctolib earliest Zahnarzt Musterstadt
Zahnarzt, Musterstadt, Deutschland: checked 4 of 4

2027-01-04 08:10
Zahnarztpraxis am Markt, Zahnarzt
  Marktplatz 3, 12345 Musterstadt (2.7 km)
  languages: de, en, tr
  appointment type: Kontrolluntersuchung
  https://www.doctolib.de/zahnmedizin/musterstadt/zahnarztpraxis-am-markt?pid=practice-5

2027-01-04 14:20
Dr. Max Beispiel, Zahnarzt
  Beispielallee 22, 12345 Musterstadt (1.9 km)
  languages: de
  appointment type: Kontrolluntersuchung
  https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel?pid=practice-4
...
```

## Contents

- [Installation](#installation)
- [Usage](#usage)
  - [Find the earliest appointment](#find-the-earliest-appointment)
  - [Search for practitioners](#search-for-practitioners)
  - [Filters](#filters)
  - [View a profile](#view-a-profile)
  - [List available slots](#list-available-slots)
  - [Look up names](#look-up-names)
  - [France and Italy](#france-and-italy)
  - [Saved searches](#saved-searches)
  - [Blocklist](#blocklist)
  - [Settings](#settings)
  - [Language](#language)
  - [Your files](#your-files)
- [Your account](#your-account)
  - [Sign in](#sign-in)
  - [Appointments](#appointments)
  - [People](#people)
  - [Calendar export](#calendar-export)
  - [Book and cancel](#book-and-cancel)
  - [Documents](#documents)
- [MCP server](#mcp-server)
  - [Let agents sign in](#let-agents-sign-in)
  - [Let agents book and cancel](#let-agents-book-and-cancel)
  - [Let agents access documents](#let-agents-access-documents)
- [Docker](#docker)
  - [Sign in on a server](#sign-in-on-a-server)
  - [Signatures](#signatures)
- [Reference](#reference)
  - [Output formats](#output-formats)
  - [Errors](#errors)
  - [Rate limits](#rate-limits)
  - [Cached profiles](#cached-profiles)
  - [Environment variables](#environment-variables)
  - [Shell completion](#shell-completion)
- [Security](#security)
- [Contributing](#contributing)
- [License](#license)
- [Disclaimer](#disclaimer)

## Installation

```sh
brew install udondan/software/doctolib   # macOS and Linux
cargo install doctolib                   # build from source
docker pull udondan/doctolib             # see Docker below
```

You can also download binaries for macOS, Windows and Linux from the
[releases page](https://github.com/udondan/doctolib/releases). For Linux, there are two kinds, each for
x86_64 and aarch64:

- `linux-gnu` is for desktops. It can open a window to [sign in](#sign-in). It requires WebKitGTK 4.1 (the
  package `libwebkit2gtk-4.1-0` on Debian and Ubuntu, `webkit2gtk4.1` on Fedora, `webkit2gtk-4.1` on Arch)
  and at least Ubuntu 22.04, Debian 12 or a similarly recent system.
- `linux-musl` is statically linked and runs anywhere, but has no window. Homebrew installs this one.

To verify a download, check the signed `SHA256SUMS.txt` (GPG key `F111A9BDD62F384A`):

```sh
gpg --verify SHA256SUMS.txt.asc SHA256SUMS.txt
sha256sum --check --ignore-missing SHA256SUMS.txt
```

## Usage

All examples use made-up data. Run any command with `--help` for details.

`doctolib` speaks German, French, Italian and English. By default, it uses the language of the Doctolib
site you search. The examples are in English; to get the same output, run `doctolib config set lang en`
(see [Language](#language)).

| Command | Description |
| --- | --- |
| [`earliest`](#find-the-earliest-appointment) | Find the earliest available appointments near a location |
| [`search`](#search-for-practitioners) | Search for practitioners and practices |
| [`profile`](#view-a-profile) | Show a profile with its practices and appointment types |
| [`slots`](#list-available-slots) | List a profile's available appointments |
| [`lookup`](#look-up-names) | Look up specialties, practitioners and practices by name |
| [`watch`](#saved-searches) | Save searches and check them for new appointments |
| [`block`, `unblock`](#blocklist) | Hide profiles from search results |
| [`config`](#settings) | Save defaults such as your location and insurance |
| [`login`, `logout`](#sign-in) | Sign in to your account |
| [`appointments`](#appointments), [`people`](#people) | List your appointments, and the people in your account |
| [`book`, `cancel`](#book-and-cancel) | Book and cancel appointments |
| [`documents`](#documents) | List and download your documents |
| [`mcp`](#mcp-server) | Start the MCP server |
| [`completion`](#shell-completion) | Set up shell completion |

### Find the earliest appointment

`earliest` lists the first available appointment of each practitioner, sorted by time:

```console
$ doctolib earliest Zahnarzt Musterstadt --insurance public --new-patient --weekday mon,fri
Zahnarzt, Musterstadt, Deutschland: checked 4 of 4
Filter: new patients, public insurance (0 without a match)
Only appointments on mon, fri, until 2027-02-28.

2027-01-04 08:10
Zahnarztpraxis am Markt, Zahnarzt
  Marktplatz 3, 12345 Musterstadt (2.7 km)
  languages: de, en, tr
  appointment type: Kontrolluntersuchung
  https://www.doctolib.de/zahnmedizin/musterstadt/zahnarztpraxis-am-markt?pid=practice-5

2027-01-04 14:20
  substitute: Dr. Paula Vertretung
...
```

It checks 10 practitioners by default and up to 50 with `--limit`, one request each. Those
with availability by tomorrow come first, then those within 3 and 14 days, then everyone else.
If someone it didn't check might have an earlier appointment, it tells you.

By default, it uses the appointment type Doctolib suggests, which is often a specialized one.
Use `--type` to look for something else. It matches words in the name of the appointment type,
and you can repeat it:

```sh
doctolib earliest Hautarzt "Frankfurt am Main" --type Sprechstunde --type Neupatient
```

### Search for practitioners

```console
$ doctolib search Zahnarzt Musterstadt --language en
Zahnarzt, Musterstadt, Deutschland: 2 results, page 1

Dr. Erika Muster, Zahnärztin
  Musterweg 1, 12345 Musterstadt (0.7 km)
  languages: de, en
  appointment type: Kontrolluntersuchung
  https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster?pid=practice-3

Zahnarztpraxis am Markt, Zahnarzt
  Marktplatz 3, 12345 Musterstadt (2.7 km)
  languages: de, en, tr
  appointment type: Kontrolluntersuchung
  https://www.doctolib.de/zahnmedizin/musterstadt/zahnarztpraxis-am-markt?pid=practice-5
```

The location can be a town, postal code or address. Distances to a town are measured from its
center, so an address gives you more accurate results. Each page has 20 results; use `--page` to
see more.

Doctolib itself can't filter by gender or distance. With `--gender` and `--radius`, `search`
therefore shows only the matches on each page:

```console
$ doctolib search Zahnarzt Musterstadt --radius 2 --gender female
Zahnarzt, Musterstadt, Deutschland: 4 results, page 1
female only: 1 on this page
within 2 km: 1 on this page

Dr. Erika Muster, Zahnärztin
  Musterweg 1, 12345 Musterstadt (0.7 km)
  languages: de, en
  appointment type: Kontrolluntersuchung
  https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster?pid=practice-3
```

### Filters

| Option | Description | `search` | `earliest` | `slots` |
| --- | --- | :-: | :-: | :-: |
| `--language en` | Language spoken (repeatable) | ✓ | ✓ | |
| `--gender female` | Gender of the practitioner; excludes practices | ✓ | ✓ | |
| `--radius 10` | Distance in km, as the crow flies | ✓ | ✓ | |
| `--telehealth` | Offers video consultations | ✓ | ✓ | |
| `--within 7` | Has availability in the next 7 days | ✓ | ✓ | |
| `--sector contracted_1` | Health insurance sector 🇫🇷 | ✓ | ✓ | |
| `--insurance public` | Accepts `public` or `private` insurance 🇩🇪 | | ✓ | ✓ |
| `--new-patient` | Accepts new patients | | ✓ | ✓ |
| `--age 6` | Accepts patients of this age; use `18m` for months | | ✓ | ✓ |
| `--type Sprechstunde` | Appointment type | | ✓ | ✓ |
| `--after 17:00`, `--before 12:00` | Time of day | | ✓ | ✓ |
| `--weekday mon,fri` | Day of the week | | ✓ | ✓ |
| `--from 2027-01-31` | First day | | ✓ | ✓ |

- If you've never been to a practice, use `--new-patient`. Many practices don't accept new
  patients.
- `search` can't filter by insurance. Check `profile` to see which insurance a practice accepts.
- With `earliest`, filtering by insurance, age or new patients takes an extra request for each
  practitioner with availability.
- If you filter by time or weekday, `earliest` searches the next 60 days. Doctolib doesn't support
  this kind of search, so practitioners are checked in the order of the search results.

### View a profile

`profile` shows the practices behind a profile and which appointment types you can book online,
including accepted insurance, age limits and prices, if available:

```console
$ doctolib profile https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster
Dr. Erika Muster, Zahnärztin
  https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster
  Musterweg 1, 12345 Musterstadt, 069 0000000
    mon  08:00-12:00, 14:00-18:00
    tue  08:00-12:00, 14:00-18:00
    wed  08:00-13:00
    thu  10:00-19:00
    fri  08:00-13:00
    transit: Marktplatz (U1, 12)
    access: Barrierefrei, 1. OG mit Aufzug
  languages: de, en
  website: https://www.example.org/
  about: Willkommen in unserer Praxis. Wir nehmen uns Zeit für Sie, auch für Kinder und Angstpatienten.

Appointment types:
  101  Kontrolluntersuchung [private, public]
  102  Professionelle Zahnreinigung [private, public], 18 years and older, 90 to 120 EUR
  103  Erstuntersuchung Neupatienten [private, public], no new patients (public)
  104  Kindersprechstunde [private, public], up to 12 years
```

Opening hours and other details require an additional request, which Doctolib sometimes refuses. If
that happens, `profile` shows everything else and explains what's missing. As with any refused
request, `doctolib` then pauses for an hour (see [Rate limits](#rate-limits)).

### List available slots

```console
$ doctolib slots https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster --type Kontrolluntersuchung --days 14
Dr. Erika Muster, Kontrolluntersuchung
  2027-01-06 09:00
  2027-01-06 11:30
  2027-01-07 16:15
  2027-01-12 08:30
  2027-01-13 17:45
  https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster
```

`slots` covers 7 days by default and up to 180 with `--days`, at about one second per 15 days. Times
are in the practice's local time zone. If a profile offers several appointment types, choose one by
its ID or part of its name:

```console
$ doctolib slots https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster
error: more than one appointment type matches

Choose one with --type:
  101 Kontrolluntersuchung
  102 Professionelle Zahnreinigung
  103 Erstuntersuchung Neupatienten
  104 Kindersprechstunde
```

If someone else covers for the practitioner, you'll see who:

```console
$ doctolib slots https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel --days 14
Dr. Max Beispiel, Kontrolluntersuchung
  2027-01-04 14:20  (substitute: Dr. Paula Vertretung)
  2027-01-08 10:40
  https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel
```

Some practices offer slots on request, which they accept or decline later. `doctolib` marks them, and
[`book`](#book-and-cancel) sends the request.

### Look up names

`lookup` finds specialties, practitioners and practices by name:

```console
$ doctolib lookup Zahnarzt
zahnmedizin  Zahnarzt
kinderzahnheilkunde  Kinderzahnarzt

Zahnarztpraxis am Markt, Zahnarzt, Musterstadt
  https://www.doctolib.de/zahnmedizin/musterstadt/zahnarztpraxis-am-markt
```

### France and Italy

Use `--country fr` or `--country it`, and enter specialties in the local language:

```sh
doctolib --country fr search dentiste Lyon --sector contracted
doctolib --country it earliest dentista Milano
```

To change the default country, set `DOCTOLIB_COUNTRY` or save it in your [settings](#settings).
Profile URLs already include the country, so `profile` and `slots` don't need the option.

`--sector` filters by French health insurance sector, e.g. `contracted_1` for secteur 1. See `--help`
for all values. Results include the sector, and prices if the practice lists them, which is common
in Italy.

### Saved searches

Nothing suitable right now? Appointments open up when other patients cancel. Save a search, or watch
a single profile:

```console
$ doctolib watch add Zahnarzt Musterstadt --after 16:00 --until 2027-02-15
Saved as 1: Zahnarzt, Musterstadt

$ doctolib watch add https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster --type Kontrolluntersuchung
Saved as 2: Dr. Erika Muster, Kontrolluntersuchung

$ doctolib watch
1  Zahnarzt, Musterstadt, until 2027-02-15
2  Dr. Erika Muster, Kontrolluntersuchung
```

The first check shows everything that's available. After that, you'll only see what's new:

```console
$ doctolib watch check
1  Zahnarzt, Musterstadt: 1 new
  2027-01-04 17:30  Dr. Erika Muster, Kontrolluntersuchung, 0.7 km
    https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster?pid=practice-3
2  Dr. Erika Muster, Kontrolluntersuchung: 1 new
  2027-01-04 17:30  Dr. Erika Muster, Kontrolluntersuchung
    https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster

$ doctolib watch remove 1
Deleted 1: Zahnarzt, Musterstadt
```

For searches, this means each practitioner's first slot if it's new or earlier than before. A slot
that was taken and opens up again counts as new. Each check covers the 10 closest practitioners with
availability in the next 60 days; change that with `--limit`.

`doctolib` doesn't run in the background, so use cron or an agent to check regularly. If there's
nothing new, it prints nothing, and cron won't send you an email:

```crontab
*/30 8-20 * * * doctolib -o text watch check
```

Checking a search takes 12 to 25 requests, a single profile about 5. Keep the
[rate limits](#rate-limits) in mind.

### Blocklist

Some practices show up in every search but will never suit you, for example because they don't accept
your insurance. Block them:

```console
$ doctolib block https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel --note "too far away"
Blocked: Dr. Max Beispiel

$ doctolib block
Dr. Max Beispiel
  https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel
  note: too far away

$ doctolib search Zahnarzt Musterstadt
Zahnarzt, Musterstadt, Deutschland: 4 results, page 1
Hidden by your blocklist: 1 (use --include-blocked to show)

...

$ doctolib unblock https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel
Unblocked: Dr. Max Beispiel
```

This hides the profile at all of its practices, and `earliest` won't waste requests on it. Blocking a
practice doesn't affect the profiles of practitioners who work there. Use `--include-blocked` to
include blocked profiles once. You can still open and book them directly.

### Settings

Save the options you'd otherwise repeat for every search:

```console
$ doctolib config set insurance public
insurance set to public

$ doctolib config set location Musterstadt
location set to Musterstadt

$ doctolib earliest Zahnarzt --limit 1
from your settings: location Musterstadt; insurance public
Zahnarzt, Musterstadt, Deutschland: checked 1 of 1 with availability in the next 1 days
Filter: public insurance (0 without a match)

2027-01-04 08:10
Zahnarztpraxis am Markt, Zahnarzt
  Marktplatz 3, 12345 Musterstadt (2.7 km)
  languages: de, en, tr
...
```

| Setting | Values | Used by |
| --- | --- | --- |
| `country` | `de`, `fr`, `it` | all commands |
| `location` | town, postal code or address | `search`, `earliest` |
| `radius` | 1 to 100 (km) | `search`, `earliest` |
| `languages` | codes such as `en,tr` | `search`, `earliest` |
| `insurance` | `public`, `private` | `earliest`, `slots`, `book` 🇩🇪 |
| `sectors` | e.g. `contracted_1` | `search`, `earliest` 🇫🇷 |
| `after`, `before` | time such as `17:00` | `earliest`, `slots` |
| `weekdays` | days such as `mon,fri` | `earliest`, `slots` |
| `lang` | `en`, `de`, `fr`, `it` | all commands, see [Language](#language) |
| `output` | `text`, `json`, `yaml` | all commands |
| `agent_login` | `on`, `off` | lets agents [sign in](#let-agents-sign-in) |
| `agent_booking` | `on`, `off` | lets agents [book and cancel](#let-agents-book-and-cancel) |
| `agent_documents` | `on`, `off` | lets agents [access documents](#let-agents-access-documents) |

Options take precedence over environment variables, which take precedence over settings. When your
settings affect a search, `doctolib` says so. Use `--no-config` to ignore them once. The saved
location only applies in your saved country.

Run `doctolib config` to see all settings and where they come from, `doctolib config unset <setting>`
to remove one, and `doctolib config path` to find the file.

### Language

Text output, error messages, prompts and `--help` are in the language of the Doctolib site you use:
German for doctolib.de, French for doctolib.fr and Italian for doctolib.it. To choose another language,
use `--lang` for one command, or save it:

```sh
doctolib --lang en earliest Zahnarzt Musterstadt
doctolib config set lang en
```

- Dates, prices and distances follow the language, e.g. `31.01.2027` in German. `--from`, `--until`,
  `--since`, `book` and `cancel` accept dates in this format as well as `2027-01-31`.
- Commands, options, settings and their values are the same in every language. So are the field names and
  `status` values in JSON and YAML. Only the `error` message is translated.
- Text from Doctolib, such as names, appointment types and notices, is shown as is.
- The MCP server always uses English for its own texts.

### Your files

| | Linux and macOS | Windows |
| --- | --- | --- |
| Settings, blocklist | `~/.config/doctolib` or `$XDG_CONFIG_HOME/doctolib` | `%APPDATA%\doctolib\config` |
| Saved searches, request history, cached profiles | `~/.local/state/doctolib` or `$XDG_STATE_HOME/doctolib` | `%LOCALAPPDATA%\doctolib\data` |

Your sign-in is stored in the system keychain. It's only kept in a file if you
[turn that on](#sign-in-on-a-server).

## Your account

These commands require a Doctolib account.

Your account works on all three sites, but you sign in to each one separately. By default, `doctolib`
uses the site of your `country` setting. For another one, add e.g. `--country it` to `login` and the
commands below. Upcoming appointments are the same on every site, so to list them, one sign-in is enough.

### Sign in

```sh
doctolib login
```

Enter your email and password in the terminal. A small window opens with Doctolib's sign-in page, fills
in your credentials and closes when you're done. If Doctolib emails you a code, you'll be asked for it.
You can save your credentials in the keychain, so that next time you'll need a code at most. If you'd
rather sign in manually in the window, leave the email empty.

- **Windows** requires Microsoft Edge WebView2, which comes with Windows 11 and most Windows 10 computers.
- **Linux** requires the [download for desktops](#installation).

- **Docker:** `doctolib` can sign in by itself in a container, see
  [Sign in on a server](#sign-in-on-a-server).

Without a window, sign in to Doctolib in Firefox, keep it open, wait 30 seconds and run
`doctolib login --from firefox`. With any other browser, or over SSH, copy the session cookie from
your browser's developer tools. `doctolib login --help` walks you through it.

Doctolib often ends sessions after less than an hour of inactivity. If `doctolib`
can open a window, commands you run in a terminal then sign in again automatically. In a container, `doctolib` can always do that if you
[provide your credentials](#sign-in-on-a-server). Otherwise, commands fail with `login_required` and
you need to sign in again.

`doctolib logout` deletes your sign-in from the keychain, and `--all` also deletes your saved
credentials. The session on Doctolib's side expires by itself.

If you don't have a keychain, you can also set `DOCTOLIB_SESSION` to the cookie. It takes precedence
over the keychain and `DOCTOLIB_SESSION_FILE`, so update or unset it once it expires. Treat the cookie like a
password. [SECURITY.md](https://github.com/udondan/doctolib/blob/main/SECURITY.md) explains how your
sign-in is protected.

#### Searching while signed in

Once you're signed in to a country's site, all requests to it use your session, including searches.
Practices may offer more to patients they know. It also means that Doctolib can link your searches to
your account. Searches on sites you haven't signed in to are anonymous.

If your session has expired, searches still work, but anonymously. To search anonymously without signing
out, set `DOCTOLIB_NO_KEYCHAIN=1`. If you use `DOCTOLIB_SESSION` or `DOCTOLIB_SESSION_FILE`, unset it.

### Appointments

```console
$ doctolib appointments
Confirmed:

  2027-01-11 15:00
  Zahnarztpraxis am Markt, Zahnarzt
    Kontrolluntersuchung
    for Mia Beispiel
    Marktplatz 3, 12345 Musterstadt
    https://www.doctolib.de/zahnmedizin/musterstadt/zahnarztpraxis-am-markt

$ doctolib appointments --past
Past:

  2026-06-09 08:30
  Dr. Erika Muster, Zahnärztin
    Kontrolluntersuchung
    for Alex Beispiel
    Musterweg 1, 12345 Musterstadt
    https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster
```

Use `--for Mia` to show appointments for one person only.

### People

`people` lists everyone you can book appointments for. Use these names with `--for`:

```console
$ doctolib people
Alex Beispiel (you), 41 years, public
Mia Beispiel, 7 years, public
```

### Calendar export

`-o ics` creates a file you can import into Apple Calendar, Google Calendar or Outlook. It works with
`appointments` and `book`:

```sh
doctolib appointments -o ics > appointments.ics
```

Entries include the practitioner, patient, appointment type and address. For calendars that other
people can see, add `--times-only`, which names every entry "Appointment" and leaves out everything
else. If you import a file again, most calendars update the existing entries. If Doctolib doesn't
provide an end time, entries are 30 minutes long.

### Book and cancel

Use a start time from `slots` or `earliest`:

```console
$ doctolib book https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster "2027-01-06 09:00" --type Kontrolluntersuchung --existing-patient
from your settings: insurance public

  2027-01-06 09:00
  Dr. Erika Muster
    Musterweg 1, 12345 Musterstadt
    Kontrolluntersuchung
    for Alex Beispiel, existing patient
    insurance: public

Book this appointment? [y/N] y
Booked:

  2027-01-06 09:00
  Dr. Erika Muster, Zahnärztin
    Kontrolluntersuchung
    for Alex Beispiel
    Musterweg 1, 12345 Musterstadt
    https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster

$ doctolib cancel "2027-01-06 09:00"

  2027-01-06 09:00
  Dr. Erika Muster, Zahnärztin
    Kontrolluntersuchung
    for Alex Beispiel
    Musterweg 1, 12345 Musterstadt
    https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster

Cancel this appointment? [y/N] y
Canceled: 2027-01-06 09:00, Dr. Erika Muster
```

`book` reserves the slot, shows the details along with any notices from the practice, and asks you to
confirm. If you decline, the slot is released.

| Option | Description |
| --- | --- |
| `--type` | Appointment type, if the profile offers several |
| `--insurance` | `public` or `private` 🇩🇪 |
| `--existing-patient` | The patient has been to this practice before |
| `--for Mia` | Book for someone else in your account |
| `--address "Musterweg 1, 12345 Musterstadt"` | Patient's address, if the practice requires one and your account doesn't have it |
| `--yes` | Skip the confirmation |

`cancel` asks you to confirm too, and warns you if the practice may charge a fee because the
appointment is less than 48 hours away. You can give a `--reason` and add a `--message` for the
practice.

`doctolib` never answers a practice's questions for you. If the practice has questions, requires a
referral or payment, nothing is booked and you get a link to the website. The same goes for details
missing from your account, such as your place of birth in France or your codice fiscale in Italy.
Bookings are never sent twice. If the response gets lost and your list of appointments doesn't
settle it, `book` fails with `outcome_unknown`. Check your appointments before you try again.

If the practice has to approve the appointment first, `book` says so and sends a request once you
confirm. The appointment is then listed as pending in `appointments` until the practice accepts it.

> [!WARNING]
> Requests, and booking or canceling in France and Italy, are untested. They follow what Doctolib's
> website does, but nobody has tried them with a real appointment yet. Check the result on the
> website, and please [report](https://github.com/udondan/doctolib/issues) whether it worked. Leave
> out personal data.

### Documents

```console
$ doctolib documents
1a2b3c4d  2027-01-07  prescription, Dr. Erika Muster, for Mia Beispiel, unread
5e6f7a8b  2026-06-09  invoice, Zahnreinigung, Dr. Erika Muster, for Alex Beispiel

$ doctolib documents download 1a2b --to ~/documents
Saved: /home/me/documents/2027-01-07 prescription Dr Erika Muster 1a2b3c4d.pdf
```

Select documents by the first few characters of their ID, or with `--for`, `--kind`, `--since` and
`--unread`. This works for listing and downloading:

```sh
doctolib documents download --since 2027-01-01 --to ~/documents
```

Downloaded files can only be read by you, and existing files are never overwritten. Doctolib may mark
documents as read when you download them.

## MCP server

For Claude Code:

```sh
claude mcp add doctolib -- doctolib mcp
```

For other clients:

```json
{
  "mcpServers": {
    "doctolib": { "command": "doctolib", "args": ["mcp"] }
  }
}
```

Then ask your agent something like:

- "Find me a dermatologist near 60311 who accepts new patients with public insurance, after 5 pm."
- "Let me know if Dr. Muster has an opening before February."
- "When is Mia's next appointment?"

| Tool | Description |
| --- | --- |
| `doctolib_earliest` | Find the earliest available appointments near a location |
| `doctolib_search` | Search for practitioners and practices |
| `doctolib_profile` | Show a profile's practices and appointment types |
| `doctolib_slots` | List a profile's available appointments |
| `doctolib_lookup` | Look up specialties, practitioners and practices by name |
| `doctolib_watch`, `doctolib_check_watches`, `doctolib_watches`, `doctolib_unwatch` | Save, check, list and delete saved searches |
| `doctolib_block`, `doctolib_unblock`, `doctolib_blocklist` | Manage the blocklist |
| `doctolib_appointments`, `doctolib_people` | List your appointments and the people in your account (requires `doctolib login`) |
| `doctolib_login` | Renew your sign-in ([opt-in](#let-agents-sign-in)) |
| `doctolib_book`, `doctolib_cancel` | Book and cancel appointments ([opt-in](#let-agents-book-and-cancel)) |
| `doctolib_documents`, `doctolib_download_documents` | List and download your documents ([opt-in](#let-agents-access-documents)) |

The server applies your settings and blocklist, and tells the agent when it does. Keep in mind that
your appointments are health data, and that the agent's model gets to see them.

If your agent uses the CLI instead of MCP, give it the
[skill](https://github.com/udondan/doctolib/blob/main/skills/doctolib/SKILL.md).

### Let agents sign in

If `doctolib` can [open a window](#sign-in), agents can renew an expired sign-in on their own. Run
`doctolib login` once and save your credentials. In Docker,
[provide them in files](#sign-in-on-a-server). Then enable it:

```sh
doctolib config set agent_login on
```

MCP clients use the `doctolib_login` tool. Agents that use the CLI run:

```sh
doctolib login --agent          # signs in, or fails with code_required
doctolib login --code 123456    # continues with the code Doctolib emailed
```

The agent never sees your password. If Doctolib emails a code, your MCP client asks you for it. If it
can't, the agent will ask you, or read the code from your email if you've given it access. The
sign-in window stays hidden unless Doctolib asks for something only you can do, such as solving a
captcha.

### Let agents book and cancel

```sh
doctolib config set agent_booking on
```

Agents can then book and cancel right away. Whether they ask you first depends on your instructions.
With the `preview` parameter, both tools only show what they would do, including prices, notices and
possible cancellation fees.

### Let agents access documents

```sh
doctolib config set agent_documents on
```

Agents can then list your documents and download them to your computer. The list includes the date,
type, practice and patient. If an agent opens a downloaded file, its model sees the contents too.

## Docker

Without a command, the image starts the MCP server. Use a volume to keep your blocklist, saved
searches and rate limits across containers:

```sh
docker run --rm -i -v doctolib:/state udondan/doctolib
docker run --rm -v doctolib:/state udondan/doctolib earliest Zahnarzt Frankfurt
```

To use your settings, mount the file:

```sh
-v ~/.config/doctolib/config.toml:/config.toml:ro -e DOCTOLIB_CONFIG=/config.toml
```

### Sign in on a server

The image contains a browser engine (WebKitGTK), so `doctolib` can sign in to your account and stay
signed in without a screen or a keychain. It needs your email and password in two files, and a file of
its own to keep the session in. Create the files with your credentials:

```sh
mkdir -m 700 secrets
$EDITOR secrets/email secrets/password
```

The container runs as user 10001, who has to be able to read them. Other users can't, because they have
no access to the directory. Then create `compose.yml`:

```yaml
services:
  doctolib:
    image: udondan/doctolib
    container_name: doctolib
    stdin_open: true # keeps the MCP server running
    restart: unless-stopped
    volumes:
      - doctolib:/state
    secrets: [email, password]
    environment:
      DOCTOLIB_EMAIL_FILE: /run/secrets/email
      DOCTOLIB_PASSWORD_FILE: /run/secrets/password
      DOCTOLIB_SESSION_FILE: /state/session/session.json

volumes:
  doctolib:
    name: doctolib

secrets:
  email:
    file: ./secrets/email
  password:
    file: ./secrets/password
```

Start it, sign in for the first time and allow `doctolib` to sign in by itself from then on:

```sh
docker compose up -d
docker exec -it doctolib doctolib login
docker exec -it doctolib doctolib config set agent_login on
```

Doctolib usually emails you a code the first time, and rarely after that. Run all commands in this
container, and let your MCP client start the server in it:

```sh
docker exec doctolib doctolib appointments
docker exec -i doctolib doctolib mcp
```

- **When the session expires**, commands and MCP tools that need your account sign in again. That takes
  about 15 seconds. Searches continue anonymously until then.
- **If Doctolib wants a code**, they fail with `code_required`. Enter it within 10 minutes with
  `doctolib login --code 123456`, or let your agent do that. This only works in a container that keeps
  running, because the sign-in waits there for the code.
- **If a sign-in fails**, `doctolib` doesn't try again by itself for an hour. After a rejected password, it
  waits until you correct the file, and after several rejected codes until you run `doctolib login`. This
  keeps your account from being locked.
- **To sign out**, run `doctolib logout` and set `agent_login` to `off`. Otherwise, `doctolib` signs in
  again the next time you use your account.
- **If Doctolib refuses the browser** or wants to check it, `doctolib` sends nothing for an hour. It
  doesn't try to get around such checks.

Without a container, the same works with the [download for Linux desktops](#installation) if you also
install Xvfb.

### Signatures

Images are signed with cosign:

```sh
cosign verify udondan/doctolib \
  --certificate-identity-regexp '^https://github.com/udondan/doctolib/' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

The server is listed in the [MCP Registry](https://registry.modelcontextprotocol.io/) as
`io.github.udondan/doctolib`. To use it with the Docker MCP Toolkit, run `mise run docker` in a clone
of this repository. It builds the image and adds it to a profile named `doctolib`, using
[docker-mcp.yml](https://github.com/udondan/doctolib/blob/main/docker-mcp.yml).

## Reference

### Output formats

`doctolib` prints text in a terminal and JSON everywhere else. Use `-o text`, `-o json` or `-o yaml` to
choose. JSON contains additional details, such as appointment type IDs:

```console
$ doctolib -o json earliest Zahnarzt Musterstadt --limit 1 | jq '.appointments[0]'
{
  "time": "2027-01-04T08:10:00.000+01:00",
  "substitute": null,
  "on_request": false,
  "practitioner": {
    "name": "Zahnarztpraxis am Markt",
    "specialty": "Zahnarzt",
    "gender": null,
    "address": {
      "street": "Marktplatz 3",
      "zipcode": "12345",
      "city": "Musterstadt"
    },
    "distance": 2.7,
    "languages": [
      "de",
      "en",
      "tr"
    ],
    "sector": null,
    "telehealth": true,
    "appointment_type": {
      "id": 301,
      "name": "Kontrolluntersuchung",
      "new_patients": true,
      "price": null,
      "agenda_ids": [
        30
      ]
    },
    "practice_id": 5,
    "url": "https://www.doctolib.de/zahnmedizin/musterstadt/zahnarztpraxis-am-markt?pid=practice-5"
  }
}
```

### Errors

Errors go to stderr in the selected format. JSON errors have a stable `status`, and the exit code is 1:

```console
$ doctolib -o json appointments
{
  "error": "you're not signed in or your session has expired: run `doctolib login`, or update DOCTOLIB_SESSION if you use it",
  "status": "login_required"
}
```

| `status` | Meaning |
| --- | --- |
| `invalid_input` | An argument is invalid |
| `ambiguous_type`, `unknown_type` | More than one appointment type matches, or none; see `candidates` |
| `not_found` | The location, profile or appointment doesn't exist |
| `no_online_booking` | The profile doesn't offer online booking |
| `blocked`, `limit_reached` | Nothing is sent until `retry_after`, see [Rate limits](#rate-limits) |
| `unavailable`, `timeout`, `unexpected_answer` | Doctolib isn't responding, or not as expected |
| `login_required` | You're not signed in, or your session has expired |
| `code_required`, `sign_in_failed` | An agent's sign-in needs a code, or failed |
| `not_enabled` | You haven't enabled this for agents |
| `slot_taken` | The slot isn't available anymore |
| `needs_website` | You have to complete the booking on the website |
| `address_missing` | The practice requires the patient's address |
| `not_released` | The slot may still be reserved; discard it on the website |
| `not_canceled` | Doctolib didn't cancel the appointment |
| `outcome_unknown` | The response was lost; check your appointments |
| `keychain_error` | The keychain, or a file that replaces it, can't be accessed |
| `state_error` | The request history can't be accessed |

### Rate limits

To avoid putting load on Doctolib, all running instances together send at most 1 request per second, 600
per hour and 2,000 per day. If Doctolib refuses a request, `doctolib` sends nothing for at least an hour.

Requests use a desktop browser's `User-Agent`. They only include cookies if you're
[signed in](#searching-while-signed-in). Each time you run a command while signed in, renewing the
session takes about three extra requests.

Locations are looked up on [Nominatim](https://nominatim.openstreetmap.org), which only receives the
location itself. Each one is looked up once and then cached. Map data ©
[OpenStreetMap contributors](https://www.openstreetmap.org/copyright).

### Cached profiles

Profiles rarely change, so `doctolib` keeps them on your computer for 24 hours. This roughly halves the
number of requests when you repeat a search that filters by insurance, age, appointment type or new
patients. Available appointments are always up to date, and `book` always loads the current profile.

If a practice has just changed something, use `--refresh` with `profile`, `slots` or `earliest` to load
it again.

### Environment variables

| Variable | Description |
| --- | --- |
| `DOCTOLIB_COUNTRY`, `DOCTOLIB_OUTPUT` | Same as `--country` and `-o` |
| `DOCTOLIB_LANG` | Same as `--lang` |
| `DOCTOLIB_CONFIG` | Path of the settings file |
| `DOCTOLIB_SESSION` | Sign-in cookie, for systems without a keychain |
| `DOCTOLIB_SESSION_FILE` | File to keep your session in instead of the keychain (not on Windows) |
| `DOCTOLIB_EMAIL_FILE`, `DOCTOLIB_PASSWORD_FILE` | Files with your email and password, for [signing in on a server](#sign-in-on-a-server) |
| `DOCTOLIB_NO_KEYCHAIN=1` | Disables the keychain |
| `DOCTOLIB_LOG`, `DOCTOLIB_LOG_FILE` | Log level, e.g. `debug`, and a file to write the log to |

`-v` and `-vv` log requests to stderr. Search terms are never logged.

### Shell completion

Completion is available for bash, zsh, fish, elvish and PowerShell. Run `doctolib completion --help`
for setup instructions.

## Security

See [SECURITY.md](https://github.com/udondan/doctolib/blob/main/SECURITY.md) for how `doctolib` handles
your sign-in and health data, and how to report a vulnerability.

## Contributing

See [CONTRIBUTING.md](https://github.com/udondan/doctolib/blob/main/CONTRIBUTING.md).

## License

[Apache-2.0](https://github.com/udondan/doctolib/blob/main/LICENSE)

## Disclaimer

This is an unofficial, independent open source project. It is not affiliated with Doctolib. Doctolib is
a trademark of its owner, and the name is only used to describe compatibility.

Use this tool at your own risk. Doctolib may change its site, refuse requests or restrict accounts at any
time. Booking and canceling affect real appointments, and practices may charge a fee for missed or late
cancellations. Check important appointments on the Doctolib website.
