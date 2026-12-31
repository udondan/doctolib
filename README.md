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

Unofficial CLI and MCP server for Doctolib: find doctors and free appointments in the
terminal, or let an AI agent do it.

> [!NOTE]
> This project is not affiliated with, endorsed by or supported by Doctolib.
> The name only describes what the tool works with.

- **Find appointments:** the earliest free ones for a speciality at a place, filtered by
  distance, insurance, age, language, gender, kind of appointment and the hours when you
  have time.
- **No account needed:** searches are anonymous and work in Germany, France and Italy.
- **Wait for a free one:** save a search, and see only what is new since the last check.
- **Your own appointments:** list, book and cancel them, for yourself and your family, and
  put them into your calendar. In Germany, with your Doctolib account.
- **Your documents:** list and save prescriptions, invoices and what else practices share
  with you.
- **For agents:** an MCP server with 19 tools, and JSON output for scripts. Agents can book
  only after you allowed it.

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
  - [The earliest appointments](#the-earliest-appointments)
  - [Search for practitioners](#search-for-practitioners)
  - [Filters](#filters)
  - [Profiles](#profiles)
  - [Free appointments of a profile](#free-appointments-of-a-profile)
  - [Specialities and names](#specialities-and-names)
  - [France and Italy](#france-and-italy)
  - [Saved searches](#saved-searches)
  - [Blocklist](#blocklist)
  - [Settings](#settings)
- [Your own appointments](#your-own-appointments)
  - [Sign in](#sign-in)
  - [Show your appointments](#show-your-appointments)
  - [People in your account](#people-in-your-account)
  - [Calendar](#calendar)
  - [Documents](#documents)
  - [Book and cancel](#book-and-cancel)
- [MCP server](#mcp-server)
  - [Let agents sign in](#let-agents-sign-in)
  - [Let agents book and cancel](#let-agents-book-and-cancel)
  - [Let agents read documents](#let-agents-read-documents)
- [Docker](#docker)
- [Output and errors](#output-and-errors)
  - [Limits](#limits)
  - [Environment variables](#environment-variables)
  - [Shell completion](#shell-completion)
- [Security](#security)
- [Development](#development)
- [License](#license)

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

The examples show made-up data. Every command takes `--help`.

| Command | Does |
| --- | --- |
| [`earliest`](#the-earliest-appointments) | Find the earliest free appointments by speciality and place |
| [`search`](#search-for-practitioners) | Search for practitioners and practices |
| [`profile`](#profiles) | Show a profile with its practices and the kinds of appointments |
| [`slots`](#free-appointments-of-a-profile) | List the free appointments of a profile |
| [`keywords`](#specialities-and-names) | Find specialities, practitioners and practices by name |
| [`watch`](#saved-searches) | Save a search and see what is new |
| [`block`, `unblock`](#blocklist) | Hide a profile from the searches |
| [`login`, `logout`](#sign-in) | Sign in to your account |
| [`appointments`](#show-your-appointments), [`people`](#people-in-your-account) | Show your appointments, and whom you can book for |
| [`documents`](#documents) | List and save your documents, like prescriptions |
| [`book`, `cancel`](#book-and-cancel) | Book and cancel appointments |
| [`config`](#settings) | Set defaults, like your place and insurance |
| [`mcp`](#mcp-server) | Run the MCP server |
| [`completion`](#shell-completion) | Print the completion script for a shell |

### The earliest appointments

`earliest` answers the most common question: who has the next free appointment? It shows
one for each practitioner, the earliest first:

```console
$ doctolib earliest Zahnarzt Musterstadt --insurance public --new --weekday mon,fri
Zahnarzt, Musterstadt, Deutschland: checked 4 of 4
Filter: for new patients with public insurance (0 without a match)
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

It needs a request for each practitioner and checks 10 by default, or up to 50 with
`--check`. It starts with everybody who has an appointment until tomorrow, then those
within 3 and 14 days, then the others, and says whether somebody it did not check can have
an earlier one.

It looks at the kind of appointment that Doctolib picks for the search, which is often a
special one. `--reason` looks at the kinds with that word in their name instead, and can be
repeated:

```sh
doctolib earliest Hautarzt "Frankfurt am Main" --reason Sprechstunde --reason Neupatient --new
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

`search` prints 20 results per page, and `--page` shows the next ones. The place is a town,
a postal code or an address. For a town, distances are measured from its center, so an
address is more precise.

Doctolib does not filter by gender or distance itself, so with `--gender` and `--radius`,
`search` shows those of the 20 on a page who fit:

```console
$ doctolib search Zahnarzt Musterstadt --radius 2 --gender female
Zahnarzt, Musterstadt, Deutschland: 4 results, page 1
only female: 1 on this page
within 2 km: 1 on this page

Dr. Erika Muster, Zahnärztin
  Musterweg 1, 12345 Musterstadt (0.7 km)
  languages: de, en
  appointment type: Kontrolluntersuchung
  https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster?pid=practice-3
```

### Filters

| Option | Keeps only | `search` | `earliest` | `slots` |
| --- | --- | :-: | :-: | :-: |
| `--language en` | practitioners who speak the language; can be repeated | ✓ | ✓ | |
| `--gender female` | female or male practitioners, no practices | ✓ | ✓ | |
| `--radius 10` | those within 10 km, as the crow flies | ✓ | ✓ | |
| `--telehealth` | those with video consultations | ✓ | ✓ | |
| `--within 7` | those with an appointment in the next 7 days | ✓ | ✓ | |
| `--sector contracted_1` | a sector of the health insurance, in France | ✓ | ✓ | |
| `--insurance public` | what `public` or `private` insurance can book, in Germany | | ✓ | ✓ |
| `--new` | what new patients can book | | ✓ | ✓ |
| `--age 6` | what this age can book; `18m` for months | | ✓ | ✓ |
| `--reason Sprechstunde` | kinds of appointments with that in their name | | ✓ | ✓ |
| `--after 17:00`, `--before 12:00` | times of the day | | ✓ | ✓ |
| `--weekday mon,fri` | days of the week | | ✓ | ✓ |
| `--from 2027-01-31` | that day and later ones | | ✓ | ✓ |

- `search` cannot filter by insurance; `profile` shows it for each kind of appointment.
- For `earliest`, `--insurance`, `--new` and `--age` take another request for each
  practitioner with a free appointment. Many consultations are closed to new patients, so
  `--new` is worth it.
- With `--after`, `--before` or `--weekday`, `earliest` shows the first one that fits for
  each practitioner and looks at the next 60 days, which takes a few requests more. Doctolib
  cannot search by time, so it checks practitioners in the order of the search.

### Profiles

`profile` shows the practices, and what can be booked online: the number and name of each
kind of appointment, for which insurance and age, the price if Doctolib names one, and
whether it is closed to new patients.

If the practice says so on its page, `profile` also shows opening hours, stations, access,
means of payment, languages and how it describes itself. That takes another request, which
Doctolib sometimes refuses. Then `profile` says so and shows the rest, and `doctolib` sends
nothing for an hour, as after every refusal (see [Limits](#limits)).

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
    stations: Marktplatz (U1, 12)
    access: Barrierefrei, 1. OG mit Aufzug
  languages: de, en
  website: https://www.example.org/
  about: Willkommen in unserer Praxis. Wir nehmen uns Zeit für Sie, auch für Kinder und Angstpatienten.

bookable online:
  101  Kontrolluntersuchung [private, public]
  102  Professionelle Zahnreinigung [private, public], from 18 years, 90 to 120 EUR
  103  Erstuntersuchung Neupatienten [private, public], no new patients (public)
  104  Kindersprechstunde [private, public], up to 12 years
```

### Free appointments of a profile

```console
$ doctolib slots https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster --reason Kontroll --days 14
Dr. Erika Muster, Kontrolluntersuchung
  2027-01-06 09:00
  2027-01-06 11:30
  2027-01-07 16:15
  2027-01-12 08:30
  2027-01-13 17:45
  https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster
```

`slots` lists 7 days, or up to 180 with `--days`, which takes about a second for each 15
days. Times are in the local time of the practice. If a profile offers several kinds of
appointments, choose one with `--reason`, by its number or a part of its name:

```console
$ doctolib slots https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster
error: several appointment types match

Choose one by its number with --reason:
  101 Kontrolluntersuchung
  102 Professionelle Zahnreinigung
  103 Erstuntersuchung Neupatienten
  104 Kindersprechstunde
```

Sometimes somebody stands in for the practitioner. `slots` and `earliest` say who:

```console
$ doctolib slots https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel --days 14
Dr. Max Beispiel, Kontrolluntersuchung
  2027-01-04 14:20  (substitute: Dr. Paula Vertretung)
  2027-01-08 10:40
  https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel
```

Some practices offer times only on request: these are marked, and the practice confirms or
declines them later. Request them on the website, `book` cannot.

### Specialities and names

`keywords` finds the names of specialities, and practitioners and practices by name:

```console
$ doctolib keywords Zahnarzt
zahnmedizin  Zahnarzt
kinderzahnheilkunde  Kinderzahnarzt

Zahnarztpraxis am Markt, Zahnarzt, Musterstadt
  https://www.doctolib.de/zahnmedizin/musterstadt/zahnarztpraxis-am-markt
```

### France and Italy

`--country fr` and `--country it` search in France and Italy. Specialities are in the
language of the country:

```sh
doctolib --country fr search dentiste Lyon --sector contracted
doctolib --country it earliest dentista Milano
```

`DOCTOLIB_COUNTRY` or a [setting](#settings) sets the country for all commands. The address
of a profile names its country, so `profile` and `slots` need no option. In France,
`--sector` keeps only practitioners in a sector of the health insurance, like
`contracted_1` (secteur 1); `--help` lists them. Results show the sector, and the price if
Doctolib names one, which is common in Italy.

### Saved searches

When nothing fits now, somebody else may cancel. Save the search, and `check` tells what is
new since the last time. `watch add` takes the options of `earliest`, or the address of a
profile:

```console
$ doctolib watch add Zahnarzt Musterstadt --after 16:00 --until 2027-02-15
Saved as 1: Zahnarzt, Musterstadt

$ doctolib watch add https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster --reason Kontroll
Saved as 2: Dr. Erika Muster, Kontrolluntersuchung

$ doctolib watch
1  Zahnarzt, Musterstadt, until 2027-02-15
2  Dr. Erika Muster, Kontrolluntersuchung
```

The first check prints everything it finds, later ones only what is new:

```console
$ doctolib watch check
1  Zahnarzt, Musterstadt: 1 new
  2027-01-04 17:30  Dr. Erika Muster, Kontrolluntersuchung, 0.7 km
    https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster?pid=practice-3
2  Dr. Erika Muster, Kontrolluntersuchung: 1 new
  2027-01-04 17:30  Dr. Erika Muster, Kontrolluntersuchung
    https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster

$ doctolib watch remove 1
Removed 1: Zahnarzt, Musterstadt
```

An appointment that was gone and is free again counts as new. For a search, it is the first
appointment of each practitioner, if that is new or earlier than before. It checks the 10
nearest who have one in the next 60 days, more with `--check`.

`doctolib` does not run in the background. To check regularly, use cron or an agent; no
sign-in is needed. When nothing is new, the text output is empty, so cron sends no mail:

```crontab
*/30 8-20 * * * doctolib -o text watch check
```

A check of 10 practitioners needs about 12 to 25 requests of the 2000 per day that
`doctolib` sends at most, see [Limits](#limits). A profile needs about 5.

### Blocklist

Some practices come up in every search and never fit, like those that offer nothing for
your insurance. Hide them:

```console
$ doctolib block https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel --note "too far away"
Blocked: Dr. Max Beispiel

$ doctolib block
Dr. Max Beispiel
  https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel
  note: too far away

$ doctolib search Zahnarzt Musterstadt
Zahnarzt, Musterstadt, Deutschland: 4 results, page 1
Hidden by your blocklist: 1 (use --no-block to include)

...

$ doctolib unblock https://www.doctolib.de/zahnmedizin/musterstadt/max-beispiel
Unblocked: Dr. Max Beispiel
```

`search` and `earliest` leave the profile out in all its practices, and `earliest` spends no
requests on it. `--no-block` includes blocked ones for one command, and `profile`, `slots`
and `book` still work for them. Blocking a practice does not block the profiles of the
practitioners who work there. The list is the file `blocklist.toml` in `~/.config/doctolib`,
or below `$XDG_CONFIG_HOME` or `%APPDATA%`.

### Settings

Set once what you would otherwise repeat for every search:

```console
$ doctolib config set insurance public
insurance is now public

$ doctolib config set place Musterstadt
place is now Musterstadt

$ doctolib earliest Zahnarzt --check 1
from your settings: place Musterstadt; insurance public
Zahnarzt, Musterstadt, Deutschland: checked 1 of 1 with an appointment within 3 days
Filter: for public insurance (0 without a match)

2027-01-04 08:10
Zahnarztpraxis am Markt, Zahnarzt
  Marktplatz 3, 12345 Musterstadt (2.7 km)
  languages: de, en, tr
...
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
| `agent_documents` | `on`, `off`            | [documents for agents](#let-agents-read-documents) over MCP |

An option wins over an environment variable, and that over the settings.
`--no-config` ignores them for one command. `place` applies only in the country of
the settings. When settings change a search, text output says so on stderr, and
the MCP server, which uses the same settings, tells the model.

`doctolib config unset <setting>` removes one, and `doctolib config path` prints
where the file is: `~/.config/doctolib/config.toml`, or below `$XDG_CONFIG_HOME`
or `%APPDATA%`. `DOCTOLIB_CONFIG` names another file. It never has your sign-in.

`doctolib config` shows all settings and where they come from:

```console
$ doctolib config
country          de  (default)
insurance        public  (file)
languages        -
place            Musterstadt  (file)
radius           -
after            -
before           -
weekdays         -
sectors          -
output           -
agent_login      -
agent_booking    -
agent_documents  -
```

## Your own appointments

For doctolib.de only, with your Doctolib account.

### Sign in

```sh
doctolib login
doctolib logout
```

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

### Show your appointments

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

`--for Mia` shows only those of one person of your account.

### People in your account

```console
$ doctolib people
Alex Beispiel (you), 41 years, public
Mia Beispiel, 7 years, public
```

Use these names for `book --for` and `appointments --for`.

### Calendar

With `-o ics`, `appointments` and `book` write a calendar file, for example for Apple
Calendar, Google Calendar or Outlook:

```sh
doctolib appointments -o ics > appointments.ics
doctolib appointments -o ics --discreet > appointments.ics   # only the times
```

The file names the practitioner, the patient, the kind of appointment and the address:

```text
BEGIN:VEVENT
UID:12@doctolib
DTSTAMP:20261230T233735Z
DTSTART:20270111T140000Z
DTEND:20270111T142000Z
STATUS:CONFIRMED
SUMMARY:Zahnarztpraxis am Markt (Mia Beispiel)
LOCATION:Marktplatz 3\, 12345 Musterstadt
DESCRIPTION:Zahnarzt\nKontrolluntersuchung\nhttps://www.doctolib.de/zahnmedi
 zin/musterstadt/zahnarztpraxis-am-markt
END:VEVENT
```

With `--discreet`, each entry is just called "Appointment", for calendars that others can
see. If you import the file again, calendars that support it update the entries. If Doctolib
does not say when an appointment ends, its entry takes 30 minutes.

### Documents

Practices share prescriptions, invoices and other documents through Doctolib:

```console
$ doctolib documents
1a2b3c4d  2027-01-07  prescription, Dr. Erika Muster, for Mia Beispiel, unread
5e6f7a8b  2026-06-09  invoice, Zahnreinigung, Dr. Erika Muster, for Alex Beispiel

$ doctolib documents download 1a2b --to ~/documents
Saved: /home/me/documents/2027-01-07 prescription Dr Erika Muster 1a2b3c4d.pdf
```

`--for Mia`, `--kind prescription`, `--since 2027-01-31` and `--unread` choose some of them.
`download` takes the start of an id, several of them, the same options, or `--all`:

```sh
doctolib documents download --since 2027-01-01 --to ~/documents
```

Each file gets the day, the kind and the practice as its name. Only you can read it, and a
file that is there already stays as it is. Doctolib may mark a document as read when you
save it.

### Book and cancel

Take the time from `slots` or `earliest`:

```console
$ doctolib book https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster "2027-01-06 09:00" --reason Kontroll --known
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

`book` reserves the time slot, shows what it would book with the notices of the practice,
and asks you to confirm. If you decline, the slot is released.

| Option of `book` | Does |
| --- | --- |
| `--reason Kontroll` | Chooses the kind of appointment, if there are several |
| `--insurance public` | Your insurance, `public` or `private` |
| `--known` | Says that the patient has been there before |
| `--for Mia` | Books for another person of your account |
| `--address "Musterweg 1, 12345 Musterstadt"` | The address, if the practice wants one and your account has none; else `book` asks for it |
| `--yes` | Books without asking |

`cancel` also shows the appointment and asks first, and warns if it is so late that the
practice may charge a fee. `--reason` and `--message` tell the practice why, and `--yes` skips
the question.

`book` never guesses: if the practice has questions, wants a referral or a payment, or has
to accept the appointment first, it books nothing and links to the website. It sends a
booking only once. If the answer gets lost, it looks at your appointments, and if that does
not tell, it fails with `outcome_unknown`: check your appointments before you try again.

## MCP server

`doctolib mcp` serves the same functions as MCP tools on stdin and stdout. For Claude Code:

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

Then ask, for example:

- "Find me a dermatologist near 60311 for new patients with public insurance, after 5 pm."
- "Tell me when Dr. Muster has something free before February."
- "When is Mia's next appointment?"

| Tool | Does |
| --- | --- |
| `doctolib_earliest` | Finds the earliest free appointments with a speciality at a place |
| `doctolib_search` | Finds practitioners and practices with a speciality at a place |
| `doctolib_profile` | Shows the practices and the kinds of appointments of a profile |
| `doctolib_slots` | Lists the free times of a profile |
| `doctolib_keywords` | Finds specialities, practitioners and practices by name |
| `doctolib_watch`, `doctolib_check_watches`, `doctolib_watches`, `doctolib_unwatch` | Save searches, find what is new, list and remove them |
| `doctolib_block`, `doctolib_unblock`, `doctolib_blocklist` | Change and show the blocklist |
| `doctolib_appointments` | Lists your appointments, after `doctolib login` |
| `doctolib_people` | Lists whom your account can book for, after `doctolib login` |
| `doctolib_documents`, `doctolib_download_documents` | List and save your documents, if you [allow it](#let-agents-read-documents) |
| `doctolib_login` | Signs in again, if you [allow it](#let-agents-sign-in) |
| `doctolib_book`, `doctolib_cancel` | Book and cancel, if you [allow it](#let-agents-book-and-cancel) |

The server uses your settings and your blocklist, and tells the model when they change a
search. Your appointments are health data: the tools pass them to the model you use.

For agents that use the CLI instead, there is a
[skill](https://github.com/udondan/doctolib/blob/main/skills/doctolib/SKILL.md).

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

### Let agents read documents

Documents say more about you than appointments, so the tools `doctolib_documents` and
`doctolib_download_documents` do nothing until you allow it in a terminal:

```sh
doctolib config set agent_documents on
```

The first one passes the list to the model you use: day, kind, practice and person. The
second one saves files on your computer. If the agent opens such a file, the model gets what
is in it.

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

## Output and errors

The output is text on a terminal and JSON otherwise; `-o text`, `-o json` and `-o yaml`
choose the format. JSON has more than the text, for example the coordinates of the place and
whether the search was complete:

```console
$ doctolib -o json earliest Zahnarzt Musterstadt --check 1 | jq '.appointments[0]'
{
  "time": "2027-01-04T08:10:00.000+01:00",
  "substitute": null,
  "request": false,
  "practitioner": {
    "name": "Zahnarztpraxis am Markt",
    "speciality": "Zahnarzt",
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
    "visit_reason": {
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

Errors go to stderr in the same format, with a stable `status`, and the exit code is 1:

```console
$ doctolib -o json appointments
{
  "error": "you are not signed in, or your session has expired: run `doctolib login`, or update DOCTOLIB_SESSION if you use it",
  "status": "login_required"
}
```

| `status` | Means |
| --- | --- |
| `invalid_input` | An option or a value cannot be used |
| `ambiguous_reason`, `unknown_reason` | Several or no kinds of appointments fit; `candidates` lists them |
| `not_found`, `no_online_booking` | There is no such place, profile or appointment, or it cannot be booked online |
| `blocked`, `limit_reached` | Nothing is sent until `retry_after`, see [Limits](#limits) |
| `unavailable`, `timeout`, `unexpected_answer` | Doctolib does not answer, or not as expected |
| `login_required`, `code_required`, `sign_in_failed` | You have to sign in, enter the code from the email, or the sign-in did not work |
| `not_enabled` | You did not allow it to agents |
| `slot_taken`, `needs_website`, `address_missing` | Nothing was booked: the time is gone, only the website can book it, or the practice wants an address |
| `not_released`, `not_canceled`, `outcome_unknown` | A slot may still be reserved, the appointment was not canceled, or nobody knows whether it worked |
| `keychain_error`, `state_error` | The keychain does not work, or the times of the requests cannot be stored |

### Limits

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

### Environment variables

| Variable | Does |
| --- | --- |
| `DOCTOLIB_COUNTRY`, `DOCTOLIB_OUTPUT` | Set the country and the output format, like `--country` and `-o` |
| `DOCTOLIB_CONFIG` | Names another file for the settings |
| `DOCTOLIB_SESSION` | Has the cookie of your sign-in, without a keychain |
| `DOCTOLIB_NO_KEYCHAIN=1` | Turns the keychain off |
| `DOCTOLIB_LOG`, `DOCTOLIB_LOG_FILE` | Set the level of the log, like `debug`, and write it to a file as well |

`-v` and `-vv` log the requests to stderr, without the search terms.

### Shell completion

`doctolib completion --help` shows how to install the completion for bash, zsh, fish, elvish
and PowerShell.

## Security

[SECURITY.md](https://github.com/udondan/doctolib/blob/main/SECURITY.md) says what `doctolib`
stores, what it sends where, and how to report a vulnerability.

## Development

See [CONTRIBUTING.md](https://github.com/udondan/doctolib/blob/main/CONTRIBUTING.md).

## License

[Apache-2.0](https://github.com/udondan/doctolib/blob/main/LICENSE)
