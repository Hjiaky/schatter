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
  // How strong an accent of one's own may be: about the most any hue reaches
  // on a screen. scripts/theme.check.mjs reads this number and holds every
  // theme to readable writing at every hue and strength up to it.
  var MAX_CHROMA = 0.3;
  // What an accent of one's own is measured against, per theme: its lightness,
  // the step to its hovered tone, the writing on it and the four grounds it
  // stands on as writing. The same numbers as theme/themes.css, which is not
  // loaded yet when this runs; scripts/theme.check.mjs holds the two together.
  var THEMES = {
    'moss-dark': { l: 0.756, lift: 0.046, on: '#1c2116', grounds: ['#1b1a17', '#201f1c', '#262421', '#2f2d29'] },
    'moss-light': { l: 0.461, lift: -0.05, on: '#f6f3eb', grounds: ['#e6e1d4', '#ece8dd', '#f6f3eb', '#e9e4d8'] },
    'contrast-dark': { l: 0.86, lift: 0.05, on: '#11190a', grounds: ['#080706', '#0e0d0b', '#141412', '#22221f'] },
    slate: { l: 0.77, lift: 0.045, on: '#0e1624', grounds: ['#141a22', '#1a2028', '#21272f', '#2c323b'] },
    paper: { l: 0.434, lift: -0.05, on: '#f6e8cf', grounds: ['#e2d4bc', '#eadcc4', '#f6e8cf', '#e5d7bf'] },
    plum: { l: 0.8, lift: 0.045, on: '#1c1505', grounds: ['#241225', '#2b192c', '#342135', '#412d42'] },
    tide: { l: 0.8, lift: 0.045, on: '#041a18', grounds: ['#001d29', '#012530', '#0a2d3a', '#183a47'] },
    dawn: { l: 0.442, lift: -0.05, on: '#fde8dc', grounds: ['#e9d5c8', '#f1ddd0', '#fde8dc', '#ecd8cb'] },
    oxblood: { l: 0.82, lift: 0.045, on: '#1f1404', grounds: ['#200404', '#2b0606', '#370808', '#550101'] },
  };
  // Writing on the accent and the accent as writing need 4.5:1; a little more
  // is asked here, so that rounding to what the screen shows cannot take it below.
  var LEAST = 4.56;
  var dark = window.matchMedia('(prefers-color-scheme: dark)');
  var current = {};

  /** 'system', or anything that is not a string, follows the system. */
  function resolve(theme) {
    if (typeof theme === 'string' && theme && theme !== 'system') return theme;
    return dark.matches ? 'moss-dark' : 'moss-light';
  }

  // Colour arithmetic, as in scripts/color.mjs: OKLCH to sRGB and WCAG contrast.
  function oklch(l, c, h) {
    var a = c * Math.cos((h * Math.PI) / 180);
    var b = c * Math.sin((h * Math.PI) / 180);
    var L = Math.pow(l + 0.3963377774 * a + 0.2158037573 * b, 3);
    var M = Math.pow(l - 0.1055613458 * a - 0.0638541728 * b, 3);
    var S = Math.pow(l - 0.0894841775 * a - 1.291485548 * b, 3);
    // Linear light, not yet bent for the screen: enough to tell range and luminance.
    return [
      4.0767416621 * L - 3.3077115913 * M + 0.2309699292 * S,
      -1.2684380046 * L + 2.6097574011 * M - 0.3413193965 * S,
      -0.0041960863 * L - 0.7034186147 * M + 1.707614701 * S,
    ];
  }
  function inRange(lin) {
    return lin[0] >= 0 && lin[0] <= 1 && lin[1] >= 0 && lin[1] <= 1 && lin[2] >= 0 && lin[2] <= 1;
  }
  function luminance(lin) {
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
  }
  function hexLuminance(hex) {
    var lin = [1, 3, 5].map(function (i) {
      var v = parseInt(hex.slice(i, i + 2), 16) / 255;
      return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
    });
    return luminance(lin);
  }
  function contrast(a, b) {
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  }
  /** The strongest chroma a hue can be shown with at a lightness, down to 0.0001. */
  function reach(l, h) {
    if (l <= 0 || l >= 1) return 0;
    var lo = 0;
    var hi = 0.4;
    for (var i = 0; i < 12; i++) {
      var mid = (lo + hi) / 2;
      if (inRange(oklch(l, mid, h))) lo = mid;
      else hi = mid;
    }
    return Math.floor(lo * 10000) / 10000;
  }

  /**
   * What an accent of one's own looks like in a theme: { l, c, h }. Hue and
   * strength are the person's. Lightness is the theme's, unless the strength
   * asked for cannot be shown at it (a deep red on a dark ground, a full yellow
   * on a light one); then it moves towards where that hue is strongest, but
   * only as far as writing on the accent, and the accent as writing on every
   * ground, stay readable. What the screen cannot show is taken off the
   * strength here, never by the browser, so the hue stays the one chosen.
   */
  function accent(theme, hue, chroma) {
    var t = THEMES[theme] || THEMES['moss-dark'];
    var h = isFinite(hue) ? ((Number(hue) % 360) + 360) % 360 : 0;
    var want = isFinite(chroma) ? Math.min(MAX_CHROMA, Math.max(0, Number(chroma))) : 0;
    var on = hexLuminance(t.on);
    var grounds = t.grounds.map(hexLuminance);
    // As strong as asked, or as the screen can show this hue here and at the hovered tone.
    function fit(l) {
      return Math.min(want, reach(l, h), reach(l + t.lift, h));
    }
    function readable(l, c) {
      var y = luminance(oklch(l, c, h));
      if (contrast(on, y) < LEAST || contrast(on, luminance(oklch(l + t.lift, c, h))) < LEAST) return false;
      for (var g = 0; g < grounds.length; g++) if (contrast(grounds[g], y) < LEAST) return false;
      return true;
    }
    var start = fit(t.l);
    // The theme check proves the theme's lightness readable at every strength; grey is the last resort.
    var best = { l: t.l, c: readable(t.l, start) ? start : 0, h: h };
    // Down, then up, in steps of 0.005: on while the hue gets stronger and writing stays readable.
    for (var dir = -1; dir <= 1; dir += 2) {
      var last = start;
      for (var k = 1; k <= 120 && last < want - 0.0005; k++) {
        var l = Math.round((t.l + dir * k * 0.005) * 1000) / 1000;
        if (l < 0.2 || l > 0.97) break;
        var c = fit(l);
        if (c < last || !readable(l, c)) break;
        last = c;
        var nearer = Math.abs(l - t.l) < Math.abs(best.l - t.l);
        if (c > best.c + 0.0005 || (nearer && c >= best.c - 0.0005)) best = { l: l, c: c, h: h };
      }
    }
    return best;
  }

  /** `data`: the settings, or the part of them that matters here: { theme, accent }. */
  function apply(data) {
    current = data && typeof data === 'object' ? data : {};
    var root = document.documentElement;
    var theme = resolve(current.theme);
    root.setAttribute('data-theme', theme);
    var own = current.accent;
    var look = own && typeof own === 'object' && isFinite(own.hue) && isFinite(own.chroma) ? accent(theme, own.hue, own.chroma) : null;
    if (look) {
      root.style.setProperty('--accent-l', String(look.l));
      root.style.setProperty('--accent-h', String(look.h));
      root.style.setProperty('--accent-c', String(look.c));
    } else {
      root.style.removeProperty('--accent-l');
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
  window.schatterTheme = { apply: apply, resolve: resolve, accent: accent, themes: THEMES, maxChroma: MAX_CHROMA };
  apply(stored);
  dark.addEventListener('change', function () {
    apply(current);
  });
})();
