(() => {
  const activityMessage = 'swiftfox-background-activity';
  let active = false;
  const protect = () => {
    if (active) return;
    active = true;
    if (window.parent !== window) window.parent.postMessage(activityMessage, '*');
  };
  window.addEventListener('message', event => {
    if (event.data === activityMessage && Array.from(window.frames).includes(event.source)) protect();
  });
  for (const type of ['beforeinput', 'input', 'change', 'play']) {
    document.addEventListener(type, event => {
      if (event.isTrusted) protect();
    }, {capture: true, passive: true});
  }
  // WebView2's audio indicator alone cannot identify silent camera or screen capture.
  // Keep a document awake after it requests a capture device.
  if (typeof MediaDevices !== 'undefined') {
    for (const name of ['getUserMedia', 'getDisplayMedia']) {
      const original = MediaDevices.prototype[name];
      if (typeof original !== 'function') continue;
      MediaDevices.prototype[name] = new Proxy(original, {
        apply(target, receiver, args) {
          protect();
          return Reflect.apply(target, receiver, args);
        }
      });
    }
  }
  Object.defineProperty(globalThis, '__swiftFoxMaySleep', {
    value: () => !active && !window.opener && !document.fullscreenElement && !document.pictureInPictureElement
  });
})();
