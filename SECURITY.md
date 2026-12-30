# Security

## Reporting a vulnerability

Please report vulnerabilities privately through
[GitHub security advisories](https://github.com/udondan/doctolib/security/advisories/new),
not in a public issue.

## Your sign-in

Searches need no login and send no cookies. `doctolib login` stores one cookie
of your browser, `KEYCLOAK_IDENTITY`, which gives access to your account at
Doctolib like a password:

- It is stored in the keychain of the operating system (macOS Keychain, Windows
  Credential Manager, Secret Service on Linux), never in a file.
- It is sent only to the identity service of Doctolib, over HTTPS. Without HTTPS,
  `doctolib` refuses to send cookies. Redirects to other sites are not followed.
- It is read from stdin, never from the command line, and is not logged. Neither
  are the cookies of the sessions it starts, which stay in memory.
- `DOCTOLIB_SESSION` passes it in the environment instead, where other programs
  of the same user can read it. Prefer the keychain.
- `doctolib logout` removes it from the keychain. If it got into wrong hands,
  sign out of Doctolib in the browser and change your password.

## Health data

Your appointments are health data. `doctolib` prints them and stores nothing.
As an MCP server, it passes them to the model of your client when the model
calls `doctolib_appointments`. Without a sign-in, that tool returns nothing.
