# Security

## Reporting a vulnerability

Please report vulnerabilities through
[GitHub security advisories](https://github.com/udondan/doctolib/security/advisories/new)
instead of opening a public issue.

## Signing in

You can search without an account, in which case no cookies are sent. Once you're signed
in to a country's site, all requests to it use your session, so Doctolib can link your searches to
your account. To avoid that, sign out or set `DOCTOLIB_NO_KEYCHAIN=1`, and unset
`DOCTOLIB_SESSION` and `DOCTOLIB_SESSION_FILE` if you use them. Each site has its own sign-in,
which is never sent to the others.

`doctolib login` stores a single cookie, `KEYCLOAK_IDENTITY`. Treat it like a password,
because it gives access to your Doctolib account.

- It is stored in the system keychain (macOS Keychain, Windows Credential Manager, or
  Secret Service on Linux). It is only stored in a file if you set
  `DOCTOLIB_SESSION_FILE`, see [Servers and containers](#servers-and-containers).
- It is only sent to Doctolib's identity service, and only over HTTPS. Redirects to
  other sites are not followed.
- It is never logged. If you copy it from a browser, `doctolib` reads it from stdin, not
  from the command line, where it would end up in your shell history. Session cookies
  derived from it stay in memory.
- `DOCTOLIB_SESSION` lets you pass it as an environment variable. Other programs running
  as your user can read that, so prefer the keychain.
- `doctolib logout` deletes it from the keychain. If someone else may have it, sign out
  of Doctolib in your browser and change your password.

How `doctolib` gets this cookie depends on your system:

- With `doctolib login`, you sign in on Doctolib's own page, in a window based on the system's web
  engine. `doctolib` fills in the email, password and code you entered in the terminal,
  and only does so on the sign-in page of the Doctolib site you chose. It doesn't read what you type into the
  window. The window is private, like a private tab in a browser. On Windows, its web
  engine still needs a temporary directory, which `doctolib` deletes when the window
  closes.
- In the Docker image, the same window opens on a virtual screen that only `doctolib` can
  access.
- With `--from firefox`, `doctolib` reads the file that Firefox uses to restore its
  windows and extracts this one cookie. It never touches browser files unless you use
  this option.
- Otherwise, you copy the cookie from your browser.

### Device cookies

To be recognized as the same device next time, the sign-in window keeps Doctolib's other
cookies in the keychain, except for those of the session. They are only used by the
sign-in window. `doctolib logout --all` deletes them.

### Saved email and password

`doctolib` only saves your email and password if you agree to it, and only in the
keychain. They are entered on Doctolib's sign-in page and used for nothing else. They
are never logged or shown to an agent. If Doctolib rejects them, `doctolib` deletes
them. `doctolib logout --all` deletes them too.

Doctolib may not ask for a code on a device it recognizes. Anyone who can use your
computer and its keychain could then sign in to your account, so don't save your
password on a shared computer.

### Servers and containers

Servers usually have no keychain, so you can use files instead. This is off unless you
set the environment variables.

- `DOCTOLIB_SESSION_FILE` names a file for the sign-in cookie and the device cookies.
  `doctolib` creates it so that only your user can access it, and refuses to use it if
  others can. It isn't encrypted: anyone who can read it, such as an administrator or
  someone with a backup of the volume, can access your account.
- `DOCTOLIB_EMAIL_FILE` and `DOCTOLIB_PASSWORD_FILE` name files that you provide, such as
  Docker secrets. `doctolib` only reads them, and never copies your password to another
  file.
- With these files and `agent_login` turned on, `doctolib` signs in by itself when the
  session has expired. After a failure it waits, so that it can't lock your account.

The Docker image runs as an unprivileged user. Its browser engine only opens Doctolib's
pages and forgets everything when it closes. WebKitGTK's own sandbox is off, as is the
default for apps, so the container is what isolates it from your system. `doctolib`
doesn't hide that it's automated and doesn't try to get around bot protection.

### Sign-in by agents

Agents can't sign in unless you run `doctolib config set agent_login on` in a terminal.
Requiring a terminal prevents accidents. It won't stop an agent that can run arbitrary
programs or edit your files.

Once enabled, an agent can start a sign-in that uses your saved email and password in a
hidden window. The agent only learns whether it worked. If Doctolib emails a code, it may
pass through the agent and its model; codes are short-lived and can only be used once.
The code reaches the window over a socket that only your user can access.

## Booking and canceling

`doctolib book` and `doctolib cancel` only make changes after you confirm or if you pass
`--yes`. The corresponding MCP tools refuse to work until you run
`doctolib config set agent_booking on` in a terminal.

After that, an agent can book and cancel without asking you, and `doctolib` doesn't check
whether you agreed. Agents can also be misled by text they come across elsewhere, so be
clear about what yours is allowed to do.

To book an appointment, `doctolib` sends back the patient details that Doctolib filled
in. They are neither stored nor logged. If the practice has to approve the appointment first,
`book` sends a request instead, and says so before you confirm.

## Health data

Your appointments and documents are health data.

- The CLI prints your appointments and doesn't store them.
- The MCP server passes them to the model you use when it calls `doctolib_appointments`.
  This covers either all upcoming or all past appointments, optionally for one person.
- `doctolib_people` passes on the names, insurance types and ages of the people in your
  account, but no dates of birth.
- Calendar files (`-o ics`) contain your appointments. `--times-only` leaves out
  everything except the times.
- `doctolib documents` lists your documents without opening them. `doctolib documents
  download` saves them as unencrypted files that only you can read, so delete them once
  you no longer need them. Files may be hosted on other servers, which don't receive your
  cookies.
- The MCP tools for documents refuse to work until you run
  `doctolib config set agent_documents on` in a terminal.

## Files on your computer

None of these files contain passwords or cookies. The only one that does is the file you
choose with `DOCTOLIB_SESSION_FILE`.

| File | Contents | Access via MCP |
| --- | --- | --- |
| Settings | Defaults such as location, insurance and preferred hours | The server uses them and tells the model which ones it applied. It can't change them. |
| Blocklist | Names and URLs of blocked profiles, and your notes | Read and write |
| Saved searches | Specialties and locations you search for, and what was available at the last check | Read and write |
| Request history | Request timestamps for rate limiting | None |
| Last sign-in | Why and when the last sign-in failed, to avoid repeating it | None |
| Locations | Locations you searched for, with coordinates | None |
| Profiles | Details of profiles you or a search accessed in the last 24 hours. Those loaded with your session are kept separately and deleted when you sign out. With `DOCTOLIB_SESSION`, they aren't saved at all. | None |

Your settings, blocklist and saved searches are never sent to Doctolib. Looking up a
location sends its name to [Nominatim](https://nominatim.openstreetmap.org).
