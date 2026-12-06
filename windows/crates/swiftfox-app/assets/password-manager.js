// SwiftFox password manager (top-level documents only).
// Offers to save a password when a login form is submitted, and fills a saved
// one when the user clicks or tabs into a login field. Credentials go only to
// the SwiftFox app on this PC; the app checks the real page origin itself.
(() => {
  if (window.top !== window || !window.chrome || !window.chrome.webview) return;
  const webview = window.chrome.webview;
  const post = (message) => {
    try { webview.postMessage(JSON.stringify(message)); } catch (_) {}
  };
  const valueSetter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
  const USER_TYPES = ['text', 'email', 'tel', 'url', ''];

  const visible = (el) => !!el && el.isConnected && el.getClientRects().length > 0 &&
    getComputedStyle(el).visibility !== 'hidden';
  const isPassword = (el) => el instanceof HTMLInputElement && el.type === 'password';
  const isUser = (el) => el instanceof HTMLInputElement && USER_TYPES.includes(el.type) &&
    !el.disabled && !el.readOnly;
  const looksLikeUser = (el) => isUser(el) &&
    (/username|email/i.test(el.autocomplete || '') || /user|login|email|account|phone/i.test(`${el.name} ${el.id}`) ||
     el.type === 'email');
  const scope = (el) => (el && (el.form || el.closest('form'))) || document;
  const passwordsIn = (root) => [...root.querySelectorAll('input[type=password]')].filter(visible);

  function userFieldFor(password) {
    const root = scope(password);
    const inputs = [...root.querySelectorAll('input')].filter((el) => visible(el) && (isUser(el) || isPassword(el)));
    for (let i = inputs.indexOf(password) - 1; i >= 0; i--) {
      if (isUser(inputs[i])) return inputs[i];
    }
    return root.querySelector('input[autocomplete~="username"]') ||
      [...root.querySelectorAll('input')].find((el) => visible(el) && looksLikeUser(el)) || null;
  }

  let lastGesture = 0;
  let fillTarget = null;
  // Multi-step sign-ins (email first, password on the next screen).
  let rememberedUser = '';
  let lastOffer = '';
  let lastOfferAt = 0;

  function capture(root) {
    const filled = passwordsIn(root).filter((el) => el.value);
    if (!filled.length) {
      const user = [...root.querySelectorAll('input')].find((el) => visible(el) && looksLikeUser(el) && el.value.trim());
      if (user) rememberedUser = user.value.trim();
      return;
    }
    let password = filled[0];
    if (filled.length > 1) {
      // Sign-up or change-password form: save the new password.
      password = filled.find((el) => /new-password/i.test(el.autocomplete || '')) || filled[filled.length - 1];
    }
    const userField = userFieldFor(password);
    const username = (userField && userField.value.trim()) || rememberedUser;
    const key = `${username}\n${password.value}`;
    const now = Date.now();
    if (key === lastOffer && now - lastOfferAt < 10000) return;
    lastOffer = key;
    lastOfferAt = now;
    post({ type: 'pw-save', username, password: password.value });
  }

  document.addEventListener('submit', (event) => {
    if (event.isTrusted) capture(event.target);
  }, true);
  document.addEventListener('click', (event) => {
    if (!event.isTrusted || !(event.target instanceof Element)) return;
    const button = event.target.closest('button, input[type=submit], input[type=image], [role=button]');
    if (button) capture(scope(button));
  }, true);
  document.addEventListener('keydown', (event) => {
    if (!event.isTrusted) return;
    if (event.key === 'Tab') lastGesture = Date.now();
    if (event.key !== 'Enter') return;
    const target = event.target;
    if (isPassword(target) || isUser(target)) capture(scope(target));
  }, true);

  // ----- Fill -----
  document.addEventListener('pointerdown', (event) => {
    if (event.isTrusted) lastGesture = Date.now();
  }, true);
  document.addEventListener('focusin', (event) => {
    const target = event.target;
    if (Date.now() - lastGesture > 1500 || target.value) return;
    const loginField = isPassword(target) ||
      (isUser(target) && (passwordsIn(scope(target)).length > 0 || looksLikeUser(target)));
    if (!loginField) return;
    fillTarget = target;
    post({ type: 'pw-fill' });
  }, true);

  function setValue(el, value) {
    el.focus();
    valueSetter.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  }

  Object.defineProperty(window, '__swiftFoxFillLogin', {
    value: (username, password) => {
      const target = fillTarget && fillTarget.isConnected ? fillTarget : document.activeElement;
      if (!(target instanceof HTMLInputElement)) return;
      const root = scope(target);
      const passwordField = isPassword(target) ? target : passwordsIn(root)[0] || null;
      const userField = passwordField ? userFieldFor(passwordField) : (isUser(target) ? target : null);
      if (userField && username) setValue(userField, username);
      if (passwordField) setValue(passwordField, password);
      (target === userField || !passwordField ? userField : passwordField)?.focus();
    },
  });
})();
