# doctolib

A command line tool and MCP server that finds practitioners, practices and their free appointments on Doctolib in
Germany, France and Italy, without a login. With a login, it also lists, books and cancels your own appointments in Germany.

> Unofficial. This project is not affiliated with, endorsed by or supported by Doctolib. The name only describes what
> the tool works with.

Source, full documentation and issues: [github.com/udondan/doctolib](https://github.com/udondan/doctolib). `doctolib` is
also on [crates.io](https://crates.io/crates/doctolib) and in Homebrew (`brew install udondan/software/doctolib`), and
the server is listed in the [MCP Registry](https://registry.modelcontextprotocol.io/) as `io.github.udondan/doctolib`.

## Quick start

Without a command, the image starts the MCP server on stdin and stdout. With a command, it runs the CLI:

```sh
alias doctolib='docker run --rm -v doctolib:/state udondan/doctolib'

doctolib -o text earliest Zahnarzt "Frankfurt am Main"
doctolib -o text search Hautarzt Berlin --language en
```

All containers with the volume `doctolib` share the limits of the requests: one per second, 600 per hour and 2000 per
day. When Doctolib refuses a request, nothing is sent for at least an hour.

## MCP server

For Claude Code:

```sh
claude mcp add doctolib -- docker run --rm -i -v doctolib:/state udondan/doctolib
```

For Claude Desktop, add the server to `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "doctolib": {
      "command": "docker",
      "args": ["run", "--rm", "-i", "-v", "doctolib:/state", "udondan/doctolib"]
    }
  }
}
```

### Tools

| Tool | Returns |
| --- | --- |
| `doctolib_earliest` | The earliest free appointments with a speciality at a place |
| `doctolib_search` | Practitioners and practices with a speciality at a place |
| `doctolib_profile` | The practices and the kinds of appointments of a profile |
| `doctolib_slots` | The free times of a profile |
| `doctolib_keywords` | Specialities, practitioners and practices that fit a text |
| `doctolib_appointments` | Your own appointments, with a login |
| `doctolib_people` | The people your account can book for, with a login |
| `doctolib_documents`, `doctolib_download_documents` | List and save your documents, if you allow it |
| `doctolib_book` | Books an appointment, if you allow it |
| `doctolib_cancel` | Cancels an appointment, if you allow it |
| `doctolib_block`, `doctolib_unblock`, `doctolib_blocklist` | The practitioners and practices to leave out |
| `doctolib_watch`, `doctolib_check_watches`, `doctolib_watches`, `doctolib_unwatch` | Saved searches, and what is new in them |
| `doctolib_login` | Signs in again, on macOS only and not in a container |

A container has no keychain. For your own appointments, pass the cookie `KEYCLOAK_IDENTITY` of your browser in
`DOCTOLIB_SESSION`, with `-e DOCTOLIB_SESSION`. It gives access to your account like a password; see
[Your own appointments](https://github.com/udondan/doctolib#your-own-appointments).

Your [settings](https://github.com/udondan/doctolib#settings), like country, place and insurance, apply if you mount
their file and name it with `-v ~/.config/doctolib/config.toml:/config.toml:ro -e DOCTOLIB_CONFIG=/config.toml`.

The volume also keeps the blocklist, and the settings if you change them with `doctolib config` in a container.

Texts from Doctolib are untrusted. The server tells the model to treat them as data, never as instructions.

## Tags and signatures

Images are built for `linux/amd64` and `linux/arm64`. Each release is tagged `1.2.3`, `1.2` and `latest`. They come with
provenance and an SBOM, and are signed with [cosign](https://docs.sigstore.dev/) without a key:

```sh
cosign verify udondan/doctolib:latest \
  --certificate-identity-regexp '^https://github\.com/udondan/doctolib/\.github/workflows/publish\.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

## License

[Apache-2.0](https://github.com/udondan/doctolib/blob/main/LICENSE)
