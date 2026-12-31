// Runs on Doctolib's sign-in page. Called with that page's URL prefix and,
// optionally, the next step and the text to fill in.
((there, step, text) => {
  // The page may have changed since `doctolib` checked.
  if (!location.href.startsWith(there)) return;
  const usable = (e) => e.offsetParent !== null && !e.disabled;
  const inputs = [...document.querySelectorAll("input")].filter(usable);
  const with_ = (kind) => inputs.filter((e) => e.autocomplete === kind);
  const fields = {
    username: with_("username"),
    password: with_("current-password"),
    code: with_("one-time-code"),
  };
  // Pick this button, because the other one creates a new account.
  const choice = [...document.querySelectorAll("button")]
    .filter(usable)
    .filter((e) => /^(einloggen|anmelden|log ?in|sign in|accedi|entra|se connecter|connexion)$/i.test(e.textContent.trim()))
    .pop();

  if (step === "choice") {
    if (choice) choice.click();
    return;
  }
  if (step) {
    const targets = fields[step];
    if (!targets.length) return;
    const set = (e, value) => {
      e.focus();
      const property = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
      property.set.call(e, value);
      e.dispatchEvent(new Event("input", { bubbles: true }));
      e.dispatchEvent(new Event("change", { bubbles: true }));
    };
    if (targets.length > 1) targets.forEach((e, i) => set(e, text[i] || ""));
    else set(targets[0], text);
    // Give the page time to register the input before submitting the form.
    setTimeout(() => {
      const form = targets[0].closest("form") || document;
      const button = form.querySelector("button[type=submit]");
      if (button && !button.disabled) button.click();
    }, 700);
    return;
  }

  // Report the state only, never the contents of the fields.
  const now = ["code", "password", "username"].find((name) => fields[name].length);
  const refused = now && fields[now].some((e) => e.getAttribute("aria-invalid") === "true");
  window.ipc.postMessage((now || (choice ? "choice" : "other")) + (refused ? " refused" : ""));
})
