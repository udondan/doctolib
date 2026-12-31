#!/usr/bin/env python3
"""Stands in for Doctolib's sign-in pages in `test-image.sh`.

Accepts one made-up user, who needs a code unless the browser is recognized.
`GET /expire` ends their session.
"""

from http.server import BaseHTTPRequestHandler, HTTPServer

REALM = "/authn/patient/realms/doctolib-patient/"
FORM = (
    "<form method=post action={}><input name=v autocomplete={}>"
    "<button type=submit>Weiter</button></form>"
)
CHOICE = "<button onclick=\"location='/authn/user'\">Einloggen</button>"


class Handler(BaseHTTPRequestHandler):
    """Answers like Doctolib. `valid` is the number of the only valid session."""

    valid = 0

    def reply(self, body="", status=200, cookies=(), to=None):
        """Sends a page, or a redirect if `to` is set."""
        self.send_response(302 if to else status)
        kind = "application/json" if self.path.endswith(".json") else "text/html"
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body.encode())))
        for cookie in cookies:
            self.send_header("Set-Cookie", cookie)
        if to:
            self.send_header("Location", to)
        self.end_headers()
        self.wfile.write(body.encode())

    def sign_in(self, *cookies):
        """Starts a session that replaces the previous one."""
        Handler.valid += 1
        number = Handler.valid
        identity = f"KEYCLOAK_IDENTITY=eyJhbGci.x.{number}; Path={REALM}"
        token = f"_doctolib_idp_access_token={number}; Path=/"
        self.reply(cookies=(identity, token, *cookies), to="/account/appointments")

    def do_GET(self):  # noqa: N802 - the name is required
        """Handles pages and data."""
        path = self.path.split("?")[0]
        cookies = self.headers.get("Cookie", "")
        known = f"_doctolib_idp_access_token={Handler.valid}" in cookies
        if path == "/expire":
            Handler.valid += 1
            self.reply()
        elif path == "/account/appointments.json":
            self.reply('{"data": {"confirmed": []}}', status=200 if known else 401)
        elif path == "/account/appointments":
            self.reply("ok", to=None if known else "/authn/start")
        elif path == "/authn/start":
            self.reply(CHOICE)
        elif path == "/authn/user":
            self.reply(FORM.format("/authn/password", "username"))
        elif path == "/auth/patient_de":
            self.reply(to=f"{REALM}renew")
        elif path == f"{REALM}renew" and f"eyJhbGci.x.{Handler.valid}" in cookies:
            self.sign_in()
        else:
            self.reply("sign in")

    def do_POST(self):  # noqa: N802 - the name is required
        """Handles the forms."""
        value = self.rfile.read(int(self.headers["Content-Length"])).decode()
        if self.path == "/authn/password" and value == "v=a%40example.org":
            self.reply(FORM.format("/authn/code", "current-password"))
        elif self.path == "/authn/code" and value == "v=made+up":
            if "device=known" in self.headers.get("Cookie", ""):
                self.sign_in()
            else:
                self.reply(FORM.format("/authn/end", "one-time-code"))
        elif self.path == "/authn/end" and value == "v=123456":
            self.sign_in("device=known; Path=/; Max-Age=9999")
        else:
            self.reply("wrong", status=400)

    def log_message(self, *_args):
        """Keeps quiet."""


if __name__ == "__main__":
    HTTPServer(("127.0.0.1", 8080), Handler).serve_forever()
