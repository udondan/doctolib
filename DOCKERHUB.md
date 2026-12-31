# doctolib

Find doctors and available appointments on Doctolib in Germany, France and Italy, from the command line or with an AI
agent via MCP. No account needed. With a German Doctolib account, you can also manage your own appointments and
documents.

> This is an unofficial project. It is not affiliated with, endorsed by or supported by Doctolib. The name only refers
> to the service it works with.

See [github.com/udondan/doctolib](https://github.com/udondan/doctolib) for the full documentation, source code and issue
tracker. `doctolib` is also available on [crates.io](https://crates.io/crates/doctolib) and via Homebrew
(`brew install udondan/software/doctolib`). The server is listed in the
[MCP Registry](https://registry.modelcontextprotocol.io/) as `io.github.udondan/doctolib`.

## Quick start

The image starts the MCP server by default. If you add a command, it runs the CLI:

```sh
alias doctolib='docker run --rm -v doctolib:/state udondan/doctolib'

doctolib -o text earliest Zahnarzt "Frankfurt am Main"
doctolib -o text search Hautarzt Berlin --language en
```

Messages are in the language of the Doctolib site you search. Add `--lang en` for English, or set `DOCTOLIB_LANG`.

Containers that use the `doctolib` volume share the rate limit of 1 request per second, 600 per hour and 2,000 per day.
If Doctolib refuses a request, nothing is sent for at least an hour.

## MCP server

Claude Code:

```sh
claude mcp add doctolib -- docker run --rm -i -v doctolib:/state udondan/doctolib
```

Claude Desktop (`claude_desktop_config.json`):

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

| Tool | Description |
| --- | --- |
| `doctolib_earliest` | Find the earliest available appointments near a location |
| `doctolib_search` | Search for practitioners and practices |
| `doctolib_profile` | Show a profile's practices and appointment types |
| `doctolib_slots` | List a profile's available appointments |
| `doctolib_lookup` | Look up specialties, practitioners and practices by name |
| `doctolib_watch`, `doctolib_check_watches`, `doctolib_watches`, `doctolib_unwatch` | Save searches and check them for new appointments |
| `doctolib_block`, `doctolib_unblock`, `doctolib_blocklist` | Hide profiles from search results |
| `doctolib_appointments`, `doctolib_people` | List the appointments and people in your account (requires sign-in) |
| `doctolib_documents`, `doctolib_download_documents` | List and download your documents (opt-in) |
| `doctolib_book`, `doctolib_cancel` | Book and cancel appointments (opt-in) |
| `doctolib_login` | Sign in to your account again (opt-in) |

The server tells the model to treat text from Doctolib as data, never as instructions.

### Your account

The image can sign in to your German account and stay signed in. Provide your email and password as Docker secrets, and
let `doctolib` keep the session in the volume:

```sh
-e DOCTOLIB_EMAIL_FILE=/run/secrets/email -e DOCTOLIB_PASSWORD_FILE=/run/secrets/password \
-e DOCTOLIB_SESSION_FILE=/state/session/session.json
```

[Sign in on a server](https://github.com/udondan/doctolib#sign-in-on-a-server) has a Compose file and explains the
details.

### Settings

To use your [settings](https://github.com/udondan/doctolib#settings) in the container, mount the file:

```sh
-v ~/.config/doctolib/config.toml:/config.toml:ro -e DOCTOLIB_CONFIG=/config.toml
```

The volume stores your blocklist and saved searches, as well as any settings you change with `doctolib config` inside a
container.

## Tags and signatures

Images are available for `linux/amd64` and `linux/arm64`. Each release is tagged as `1.2.3`, `1.2` and `latest`. Images
include provenance and an SBOM, and are signed with [cosign](https://docs.sigstore.dev/) (keyless):

```sh
cosign verify udondan/doctolib:latest \
  --certificate-identity-regexp '^https://github\.com/udondan/doctolib/\.github/workflows/publish\.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

## License

[Apache-2.0](https://github.com/udondan/doctolib/blob/main/LICENSE)
