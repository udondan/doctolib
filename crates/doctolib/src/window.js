// Runs on the page where Doctolib signs users in, only there. Called with
// the start of its address and what to do next: nothing, or a step and the text
// for it.
((there, step, text) => {
  // The page can have changed since `doctolib` looked.
  if (!location.href.startsWith(there)) return;
  const usable = (e) => e.offsetParent !== null && !e.disabled;
  const inputs = [...document.querySelectorAll("input")].filter(usable);
  const with_ = (kind) => inputs.filter((e) => e.autocomplete === kind);
  const fields = {
    username: with_("username"),
    password: with_("current-password"),
    code: with_("one-time-code"),
  };
  // Only this button. The other one starts a new account.
  const choice = [...document.querySelectorAll("button")]
    .filter(usable)
    .filter((e) => /^(einloggen|anmelden|log ?in|sign in)$/i.test(e.textContent.trim()))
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
    // The page has to notice the text before it takes the form.
    setTimeout(() => {
      const form = targets[0].closest("form") || document;
      const button = form.querySelector("button[type=submit]");
      if (button && !button.disabled) button.click();
    }, 700);
    return;
  }

  // Never what is in the fields.
  const now = ["code", "password", "username"].find((name) => fields[name].length);
  const refused = now && fields[now].some((e) => e.getAttribute("aria-invalid") === "true");
  window.ipc.postMessage((now || (choice ? "choice" : "other")) + (refused ? " refused" : ""));
})
