# Security

## Reporting a vulnerability

Please report vulnerabilities privately through
[GitHub security advisories](https://github.com/udondan/doctolib/security/advisories/new),
not in a public issue.

## Your sign-in

Searches need no login and send no cookies, in every country. The sign-in and your
own appointments work with doctolib.de only: the cookie never goes to doctolib.fr
or doctolib.it, also when an MCP client searches there. `doctolib login` stores one cookie,
`KEYCLOAK_IDENTITY`, which gives access to your account at Doctolib like a
password:

- On macOS, you sign in on the page of Doctolib in a window of `doctolib`. It
  uses the web engine of the system. `doctolib` fills in the email, the password
  and the code that you gave it, only on the page to sign in at doctolib.de. It
  does not read what you type there, and the window leaves nothing on the disk.
- So that Doctolib recognizes the window as the same device next time, `doctolib`
  keeps the window's other cookies of Doctolib in the keychain, but not those of the
  session. Only the window gets them back. `doctolib logout --all` removes them.
- `doctolib` keeps your email and password only if you say so, and only in the
  keychain. They go to the page of Doctolib and nowhere else, are never logged, and
  no agent gets to see them. If Doctolib refuses them, they are removed.
  `doctolib logout --all` removes them as well. Doctolib may not ask a device that it
  knows for a code. So with them in the keychain, somebody who can use your computer
  and its keychain can sign in to your account: save them only on a computer that
  nobody else uses.
- Agents cannot sign in unless you allow it with `doctolib config set agent_login on`.
  `doctolib` refuses to set this without a terminal. That keeps an agent from doing it
  by accident, but an agent that can run any program or change your files can get
  around it. After that, an agent can start a sign-in in a hidden window of `doctolib`,
  which uses the saved email and password. The agent learns only whether it worked. A
  code from Doctolib can pass through the agent and its model; it works once and for a
  short time. It reaches the window over a socket that only your user can open.
- With `--from firefox`, `doctolib` reads the file with which Firefox restores
  its windows, and takes only this cookie from it. It never reads files of a
  browser without this option.
- Elsewhere, you copy the cookie from your browser.

- It is stored in the keychain of the operating system (macOS Keychain, Windows
  Credential Manager, Secret Service on Linux), never in a file.
- It is sent only to the identity service of Doctolib, over HTTPS. Without HTTPS,
  `doctolib` refuses to send cookies. Redirects to other sites are not followed.
- A copied cookie is read from stdin, never from the command line. No cookie is
  logged. Those of the sessions that `doctolib` starts stay in memory.
- `DOCTOLIB_SESSION` passes it in the environment instead, where other programs
  of the same user can read it. Prefer the keychain.
- `doctolib logout` removes it from the keychain. If it got into wrong hands,
  sign out of Doctolib in the browser and change your password.

## Booking and cancelling

`doctolib book` and `doctolib cancel` change your appointments only after a yes or
with `--yes`. The tools of the MCP server refuse to do either until you allow it with
`doctolib config set agent_booking on`, which `doctolib` refuses to set without a
terminal. After that, an agent can book and cancel without asking you: `doctolib` does
not check whether you agreed. An agent can also be misled by texts that it reads
elsewhere, so tell it what it may do. `doctolib` books only what
can be booked right away: a time that the practice has to confirm is left to the website.
For a booking,
`doctolib` sends Doctolib the details of the patient that Doctolib itself filled in,
and does not store or log them.

## Settings

`doctolib config` keeps your settings, like your place, your kind of insurance and when
you have time, in a plain file. It never has a password or a cookie. The MCP server
uses them and names those it used to the model of your client, but has no tool to
change them.

The blocklist is a plain file in the same directory, with the names of the profiles and your
notes. It is never sent to Doctolib. The MCP server can change it, and passes its
entries to the model of your client.

Saved searches are a plain file with the times of the requests, in
`~/.local/state/doctolib`. They have the specialities and places that you look for, and
what was free at the last check. The MCP server can read and change them.

## Health data

Your appointments, always those at doctolib.de, are health data. `doctolib` prints them and stores nothing.
As an MCP server, it passes them to the model of your client when the model
calls `doctolib_appointments`: the upcoming ones, or all past ones if the model asks
for those. It can also limit them to one person of the account. Without a sign-in,
that tool returns nothing. `doctolib_people` passes on the names of the people of the
account, their insurance and their age, but no dates of birth.

`doctolib documents` lists the documents of your account without opening them, and
`doctolib documents download` stores them as files where you say, readable only by you.
They are not encrypted, so delete them when you do not need them any more. A file can be on a
server other than doctolib.de; it does not get your cookies. The tools of the MCP server do
this only after `doctolib config set agent_documents on`, which needs a terminal.

A calendar file (`-o ics`) contains your appointments too. With `--discreet`, it names
only their times.
