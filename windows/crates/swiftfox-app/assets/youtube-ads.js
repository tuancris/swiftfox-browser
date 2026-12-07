(() => {
  const host = location.hostname;
  if ((host !== 'youtube.com' && !host.endsWith('.youtube.com')) || window.top !== window) return;

  const adFields = ['adPlacements', 'playerAds', 'adSlots'];
  function stripPlayerAds(payload) {
    if (!payload || typeof payload !== 'object') return false;
    let changed = false;
    for (const player of [payload, payload.playerResponse]) {
      if (!player || typeof player !== 'object') continue;
      for (const key of adFields) {
        if (Object.hasOwn(player, key)) changed = delete player[key] || changed;
      }
    }
    return changed;
  }

  function isPlayerResponse(url) {
    if (!url) return false;
    try {
      const endpoint = new URL(url);
      return (endpoint.hostname === 'youtube.com' || endpoint.hostname.endsWith('.youtube.com')) &&
        endpoint.pathname === '/youtubei/v1/player';
    } catch {
      return false;
    }
  }

  function cleanText(body) {
    try {
      const payload = JSON.parse(body);
      if (stripPlayerAds(payload)) return JSON.stringify(payload);
    } catch {
      // The player handles non-JSON and failed responses.
    }
    return body;
  }

  const initialPlayer = Object.getOwnPropertyDescriptor(window, 'ytInitialPlayerResponse');
  if (!initialPlayer) {
    let value;
    Object.defineProperty(window, 'ytInitialPlayerResponse', {
      configurable: true,
      enumerable: true,
      get: () => value,
      set(next) {
        stripPlayerAds(next);
        value = next;
      },
    });
  }

  const responseJson = Response.prototype.json;
  Response.prototype.json = function () {
    const result = responseJson.call(this);
    if (!isPlayerResponse(this.url)) return result;
    return result.then(payload => {
      stripPlayerAds(payload);
      return payload;
    });
  };

  const responseText = Response.prototype.text;
  Response.prototype.text = function () {
    const result = responseText.call(this);
    return isPlayerResponse(this.url) ? result.then(cleanText) : result;
  };

  for (const key of ['response', 'responseText']) {
    const descriptor = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, key);
    if (!descriptor?.configurable || !descriptor.get) continue;
    Object.defineProperty(XMLHttpRequest.prototype, key, {
      ...descriptor,
      get() {
        const body = descriptor.get.call(this);
        if (this.readyState !== XMLHttpRequest.DONE || !isPlayerResponse(this.responseURL)) return body;
        if (typeof body === 'string') return cleanText(body);
        if (this.responseType === 'json') stripPlayerAds(body);
        return body;
      },
    });
  }

  const skipSelector = [
    '.ytp-ad-skip-button',
    '.ytp-ad-skip-button-modern',
    '.ytp-skip-ad-button',
    '.ytp-ad-overlay-close-button',
  ].join(', ');
  const attempted = new WeakMap();

  function skipAd() {
    if (document.hidden) return;
    const player = document.getElementById('movie_player');
    if (!player?.classList.contains('ad-showing')) return;

    for (const button of player.querySelectorAll(skipSelector)) {
      if (!button.disabled && button.getAttribute('aria-disabled') !== 'true' &&
          button.getClientRects().length && getComputedStyle(button).visibility === 'visible') {
        button.click();
        return;
      }
    }

    // Only seek while the player displays a linear ad overlay. Never touch the
    // main video's muted state, volume or playback rate.
    const overlay = player.querySelector('.ytp-ad-player-overlay');
    const video = player.querySelector('video.html5-main-video');
    if (!overlay?.getClientRects().length || !video || video.paused || video.seeking ||
        !video.currentSrc || !Number.isFinite(video.duration) || video.duration <= 0) return;

    const target = video.duration - 0.12;
    if (target <= video.currentTime) return;
    for (let index = 0; index < video.seekable.length; index++) {
      if (video.seekable.start(index) > target || video.seekable.end(index) < target) continue;
      const previous = attempted.get(video);
      if (previous?.src === video.currentSrc && previous.duration === video.duration &&
          performance.now() - previous.time < 1500) return;
      attempted.set(video, { src: video.currentSrc, duration: video.duration, time: performance.now() });
      if (player.classList.contains('ad-showing')) video.currentTime = target;
      return;
    }
  }

  let timer;
  function refresh() {
    clearInterval(timer);
    if (!document.hidden) {
      skipAd();
      timer = setInterval(skipAd, 350);
    }
  }
  document.addEventListener('visibilitychange', refresh);
  window.addEventListener('pagehide', () => clearInterval(timer));
  window.addEventListener('pageshow', refresh);
  refresh();
})();
