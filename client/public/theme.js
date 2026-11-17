// Sets the theme on <html> before anything is painted, so the page never
// shows in one theme and then jumps to another. Loaded as a plain script in
// <head>, ahead of the stylesheet; the app calls the same function when the
// setting changes (window.schatterTheme, lib/themes.ts), so there is one place
// that turns the setting into what the page wears.
//
// A file of its own, not a script in the page: the content security policy
// allows scripts from this origin only.
(function () {
  var KEY = 'schatter.settings';
  // How strong an accent of one's own may be. scripts/theme.check.mjs reads
  // this number and holds every theme to readable writing up to it.
  var MAX_CHROMA = 0.15;
  var dark = window.matchMedia('(prefers-color-scheme: dark)');
  var current = {};

  /** 'system', or anything that is not a string, follows the system. */
  function resolve(theme) {
    if (typeof theme === 'string' && theme && theme !== 'system') return theme;
    return dark.matches ? 'moss-dark' : 'moss-light';
  }

  /** `data`: the settings, or the part of them that matters here: { theme, accent }. */
  function apply(data) {
    current = data && typeof data === 'object' ? data : {};
    var root = document.documentElement;
    root.setAttribute('data-theme', resolve(current.theme));
    var accent = current.accent;
    var own =
      accent && typeof accent === 'object' && isFinite(accent.hue) && isFinite(accent.chroma)
        ? accent
        : null;
    if (own) {
      root.style.setProperty('--accent-h', String(((Number(own.hue) % 360) + 360) % 360));
      root.style.setProperty('--accent-c', String(Math.min(MAX_CHROMA, Math.max(0, Number(own.chroma)))));
    } else {
      root.style.removeProperty('--accent-h');
      root.style.removeProperty('--accent-c');
    }
    window.dispatchEvent(new Event('schatter-theme'));
  }

  var stored = null;
  try {
    stored = JSON.parse(window.localStorage.getItem(KEY) || 'null');
  } catch (e) {
    // No storage, or not JSON: the system decides.
  }
  window.schatterTheme = { apply: apply, resolve: resolve, maxChroma: MAX_CHROMA };
  apply(stored);
  dark.addEventListener('change', function () {
    apply(current);
  });
})();
