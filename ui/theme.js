"use strict";
// Wears a theme: the one chosen in Settings → App → Appearance, else the one T3 Code
// uses. Themes are JSON files in theme folders (src/themes.rs, themes/README.md);
// none is built in. The palette engine below is a port of T3 Code's own
// (apps/web/src/themePalette.ts, createVividThemeColors), so a theme made from a
// canvas and an accent gets the same colours here as in T3 Code.


const Theme = (() => {
  // ---- colour math (sRGB 0-255 <-> OKLCH), as in T3 Code
  const toLin = (c) => ((c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  const fromLin = (c) => Math.round(Math.min(1, Math.max(0, c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055)) * 255);
  function rgbToOklch({ r, g, b }) {
    const [R, G, B] = [toLin(r), toLin(g), toLin(b)];
    const l = Math.cbrt(0.4122214708 * R + 0.5363325363 * G + 0.0514459929 * B);
    const m = Math.cbrt(0.2119034982 * R + 0.6806995451 * G + 0.1073969566 * B);
    const s = Math.cbrt(0.0883024619 * R + 0.2817188376 * G + 0.6299787005 * B);
    const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
    const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    const bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    return { L, C: Math.hypot(a, bb), h: ((Math.atan2(bb, a) * 180) / Math.PI + 360) % 360 };
  }
  function oklchToLinear({ L, C, h }) {
    const hr = (h * Math.PI) / 180;
    const a = C * Math.cos(hr);
    const b = C * Math.sin(hr);
    const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
    const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
    const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
    return [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s];
  }
  function gamut(c) {
    const ok = (C) => oklchToLinear({ ...c, C }).every((v) => v >= -0.0001 && v <= 1.0001);
    if (ok(c.C)) return c;
    let lo = 0;
    let hi = c.C;
    for (let i = 0; i < 24; i++) {
      const mid = (lo + hi) / 2;
      if (ok(mid)) lo = mid;
      else hi = mid;
    }
    return { ...c, C: lo };
  }
  function oklchToRgb(c) {
    const [r, g, b] = oklchToLinear(gamut(c));
    return { r: fromLin(r), g: fromLin(g), b: fromLin(b) };
  }
  const num = (v, p) => (Math.abs(v) < 10 ** -p / 2 ? 0 : v).toFixed(p).replace(/(?:\.0+|(\.[0-9]*?)0+)$/, "$1");
  const fmt = (c) => {
    c = gamut(c);
    return `oklch(${num(c.L, 5)} ${num(c.C, 5)} ${num(c.C < 5e-7 ? 0 : c.h, 2)})`;
  };
  const rgbStr = (rgb) => fmt(rgbToOklch(rgb));

  /** Parses #rgb, #rrggbb, rgb() and oklch() colours. Returns sRGB 0-255 or null. */
  function parse(v) {
    if (typeof v !== "string") return null;
    v = v.trim().toLowerCase();
    let m = v.match(/^#([0-9a-f]{3,8})$/);
    if (m) {
      let h = m[1];
      if (h.length <= 4) h = [...h].map((x) => x + x).join("");
      return { r: parseInt(h.slice(0, 2), 16), g: parseInt(h.slice(2, 4), 16), b: parseInt(h.slice(4, 6), 16) };
    }
    m = v.match(/^oklch\(\s*([\d.]+)(%?)\s+([\d.]+)\s+([\d.]+)/);
    if (m) return oklchToRgb({ L: +m[1] / (m[2] ? 100 : 1), C: +m[3], h: +m[4] });
    m = v.match(/^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)/);
    if (m) return { r: +m[1], g: +m[2], b: +m[3] };
    return null;
  }
  const lum = ({ r, g, b }) => {
    const f = (c) => ((c /= 255) <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
  };
  const contrast = (a, b) => {
    const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
    return (x + 0.05) / (y + 0.05);
  };
  const mix = (a, b, t) => ({ r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t });

  function solveL(base, against, min, dir) {
    let lo = dir === "lighter" ? base.L : 0;
    let hi = dir === "lighter" ? 1 : base.L;
    if (contrast(oklchToRgb(base), against) >= min) return base;
    for (let i = 0; i < 18; i++) {
      const mid = (lo + hi) / 2;
      const ok = contrast(oklchToRgb({ ...base, L: mid }), against) >= min;
      if (ok === (dir === "lighter")) hi = mid;
      else lo = mid;
    }
    return { ...base, L: dir === "lighter" ? hi : lo };
  }
  const LIGHT_FG = { r: 255, g: 250, b: 255 };
  const DARK_FG = { r: 36, g: 21, b: 35 };
  function readableFg(bg) {
    const l = contrast(bg, LIGHT_FG);
    const d = contrast(bg, DARK_FG);
    if (Math.max(l, d) >= 4.5) return l >= d ? LIGHT_FG : DARK_FG;
    return contrast(bg, { r: 255, g: 255, b: 255 }) >= contrast(bg, { r: 0, g: 0, b: 0 }) ? { r: 255, g: 255, b: 255 } : { r: 0, g: 0, b: 0 };
  }
  function readableText(bg, fg, amount, min) {
    const soft = mix(fg, bg, amount);
    if (contrast(soft, bg) >= min) return soft;
    let best = fg;
    let lo = 0;
    let hi = amount;
    for (let i = 0; i < 12; i++) {
      const t = (lo + hi) / 2;
      const c = mix(fg, bg, t);
      if (contrast(c, bg) >= min) {
        best = c;
        lo = t;
      } else hi = t;
    }
    return best;
  }
  const mutedText = (bg, fg) => readableText(bg, fg, 1, lum(bg) < 0.179 ? 5.082 : 4.705);

  function statusColors(canvas) {
    const dark = lum(canvas) < 0.179;
    const std = dark
      ? { error: "#fb414a", errorForeground: "#ff6467", warning: "#fe9a00", warningForeground: "#ffb900" }
      : { error: "#fb2c36", errorForeground: "#c10007", warning: "#fe9a00", warningForeground: "#bb4d00" };
    const surf = (v) => mix(canvas, parse(v), dark ? 0.16 : 0.08);
    const on = (v, s) => fmt(solveL(rgbToOklch(parse(v)), s, 4.6, dark ? "lighter" : "darker"));
    const es = surf(std.error);
    const ws = surf(std.warning);
    return {
      error: rgbStr(parse(std.error)),
      errorForeground: on(std.errorForeground, es),
      errorSurface: rgbStr(es),
      warning: rgbStr(parse(std.warning)),
      warningForeground: on(std.warningForeground, ws),
      warningSurface: rgbStr(ws),
    };
  }

  /** T3 Code's createVividThemeColors: a full palette from a canvas and an accent. */
  function vivid(canvasValue, accentValue) {
    const canvasRgb = parse(canvasValue) || { r: 10, g: 10, b: 10 };
    const accentRgb = parse(accentValue) || { r: 52, g: 107, b: 241 };
    const canvas = rgbToOklch(canvasRgb);
    const accent = rgbToOklch(accentRgb);
    const dark = lum(canvasRgb) < 0.179;
    const hue = accent.C < 0.02 ? canvas.h : accent.h;
    const tintC = Math.min(0.045, Math.max(0.008, accent.C * 0.22));
    const step = dark ? 1 : -1;
    const at = (dL, C = tintC) => ({ L: Math.min(0.98, Math.max(0.05, canvas.L + step * dL)), C, h: hue });
    const textBase = { L: dark ? 0.95 : 0.2, C: Math.min(0.035, accent.C * 0.25), h: hue };
    const textRgb = oklchToRgb(solveL(textBase, canvasRgb, 7, dark ? "lighter" : "darker"));
    const fgOn = (rgb) => fmt(solveL(textBase, rgb, 4.6, dark ? "lighter" : "darker"));
    const action = { L: Math.min(0.85, Math.max(0.35, accent.L + (dark ? 0.06 : -0.02))), C: Math.max(accent.C * 0.9, 0.06), h: (hue + 50) % 360 };
    const sidebar = at(0.045, tintC * 1.4);
    const surfaceRaised = at(0.05);
    const muted = at(dark ? 0.06 : 0.04, Math.min(0.06, accent.C * 0.35));
    const secondary = at(dark ? 0.1 : 0.06, Math.min(0.09, accent.C * 0.5));
    const accentSurface = at(dark ? 0.13 : 0.08, Math.min(0.11, accent.C * 0.55));
    const updateSurface = at(dark ? 0.14 : 0.09, Math.min(0.12, accent.C * 0.55));
    return {
      ...statusColors(canvasRgb),
      canvas: rgbStr(canvasRgb),
      toolbarBorder: fmt(at(dark ? 0.14 : 0.1, Math.min(0.08, accent.C * 0.4))),
      surface: fmt(at(0.015)),
      surfaceRaised: fmt(surfaceRaised),
      surfaceOverlay: fmt(at(0.075)),
      text: rgbStr(textRgb),
      textMuted: rgbStr(mutedText(canvasRgb, textRgb)),
      border: fmt(at(dark ? 0.16 : 0.12, Math.min(0.07, accent.C * 0.35))),
      input: fmt(at(dark ? 0.21 : 0.16, Math.min(0.08, accent.C * 0.4))),
      focus: rgbStr(accentRgb),
      accent: rgbStr(accentRgb),
      accentForeground: rgbStr(readableFg(accentRgb)),
      secondary: fmt(secondary),
      secondaryForeground: fgOn(oklchToRgb(secondary)),
      muted: fmt(muted),
      mutedForeground: rgbStr(readableText(oklchToRgb(muted), textRgb, 1, 4.6)),
      placeholder: rgbStr(readableText(oklchToRgb(surfaceRaised), textRgb, 1, 4.6)),
      iconMuted: rgbStr(mutedText(canvasRgb, textRgb)),
      update: rgbStr(accentRgb),
      updateForeground: fgOn(oklchToRgb(updateSurface)),
      updateSurface: fmt(updateSurface),
      accentSurface: fmt(accentSurface),
      accentSurfaceForeground: fgOn(oklchToRgb(accentSurface)),
      messageAction: fmt(action),
      messageActionForeground: rgbStr(readableFg(oklchToRgb(action))),
      codeBackground: fmt(at(0.035, tintC * 0.8)),
      codeForeground: rgbStr(textRgb),
      sidebar: fmt(sidebar),
      sidebarForeground: fgOn(oklchToRgb(sidebar)),
      sidebarMutedForeground: rgbStr(mutedText(oklchToRgb(sidebar), textRgb)),
      sidebarControlSurface: fmt(at(dark ? 0.1 : 0.07, tintC * 1.5)),
      sidebarRowHover: fmt(at(dark ? 0.08 : 0.06, Math.min(0.08, accent.C * 0.45))),
      sidebarRowActive: fmt(at(dark ? 0.12 : 0.09, Math.min(0.1, accent.C * 0.55))),
      sidebarRowSelected: fmt(at(dark ? 0.14 : 0.1, Math.min(0.11, accent.C * 0.6))),
      sidebarBorder: fmt(at(dark ? 0.17 : 0.12, Math.min(0.08, accent.C * 0.4))),
    };
  }

  const systemDark = () => !window.matchMedia || window.matchMedia("(prefers-color-scheme: dark)").matches;

  /**
   * A theme file's palette for one appearance: { appearance, colors }.
   * Three formats: T3 Code's custom one (`canvas` and `accent`, one appearance),
   * and the built-in one (`colors`, and a dark variant in `variants.dark`, or
   * one `appearance`). Missing roles come from `base`, the stock palette of
   * that appearance.
   */
  function palette(data, wantDark, base) {
    if (data.canvas && data.accent) {
      const appearance = data.appearance === "light" ? "light" : "dark";
      return { appearance, colors: { ...vivid(data.canvas, data.accent), ...(data.colors || {}) } };
    }
    const dark = data.variants && data.variants.dark;
    const appearance = dark ? (wantDark ? "dark" : "light") : data.appearance === "dark" ? "dark" : "light";
    const fill = (base && base(appearance === "dark")) || {};
    const own = appearance === "dark" && dark ? dark : data.colors || {};
    return { appearance, colors: { ...fill, ...own } };
  }

  /**
   * The palette to wear, or null to keep the stock palette in styles.css.
   * `prefs`: Settings → App → Appearance. `t3`: T3 Code's theme (the t3_theme command).
   * `themes`: the theme files (the list_themes command).
   */
  function resolve(prefs, t3, themes) {
    const byId = (id) => (themes || []).find((t) => t.id === id && t.data);
    const stock = byId("t3-code");
    const base = stock ? (dark) => (dark ? stock.data.variants?.dark : stock.data.colors) : null;
    const sys = systemDark();
    const chosen = prefs && prefs.theme ? byId(prefs.theme) : null;
    if (chosen) {
      const dark = prefs.mode === "dark" || (prefs.mode !== "light" && sys);
      return palette(chosen.data, dark, base);
    }
    // Follow T3 Code: its custom theme file, else its built-in theme by id.
    const file = t3 && t3.file && typeof t3.file === "object" ? t3.file : null;
    if (file && (file.canvas || file.colors)) return palette(file, sys, base);
    const id = (t3 && t3.id) || "";
    const builtin = byId(id.replace(/^t3-(?!code|chat)/, "")) || stock;
    if (!builtin) return null;
    const dark = id === "light" ? false : id === "dark" ? true : sys;
    return palette(builtin.data, dark, base);
  }

  /**
   * Settings → App → Appearance → Contrast, 50 to 200 percent, as in T3 Code: the
   * contrast of borders and muted text. More moves them toward the text
   * colour, less toward the canvas.
   */
  function withContrast(colors, percent) {
    const k = (percent || 100) / 100;
    const canvas = parse(colors.canvas);
    const text = parse(colors.text);
    if (Math.abs(k - 1) < 0.001 || !canvas || !text) return colors;
    const out = { ...colors };
    const shift = (key, strength) => {
      const c = parse(colors[key]);
      if (!c) return;
      out[key] = rgbStr(k > 1 ? mix(c, text, Math.min(0.9, (k - 1) * strength)) : mix(c, canvas, Math.min(0.9, (1 - k) * strength * 1.6)));
    };
    for (const key of ["border", "input", "toolbarBorder", "sidebarBorder"]) shift(key, 0.45);
    for (const key of ["textMuted", "mutedForeground", "placeholder", "iconMuted", "sidebarMutedForeground"]) shift(key, 0.6);
    return out;
  }

  const VARS = {
    canvas: "--canvas", surface: "--surface", surfaceRaised: "--surface-raised", surfaceOverlay: "--surface-overlay",
    text: "--text", textMuted: "--text-muted", border: "--border", input: "--input", focus: "--focus",
    accent: "--accent", accentForeground: "--accent-fg", secondary: "--secondary", secondaryForeground: "--secondary-fg",
    muted: "--muted", mutedForeground: "--muted-fg", placeholder: "--placeholder", iconMuted: "--icon-muted",
    error: "--error", errorForeground: "--error-fg", errorSurface: "--error-surface",
    warning: "--warning", warningForeground: "--warning-fg", warningSurface: "--warning-surface",
    update: "--info", updateForeground: "--info-fg", updateSurface: "--info-surface",
    accentSurface: "--accent-surface", accentSurfaceForeground: "--accent-surface-fg",
    messageAction: "--qa", messageActionForeground: "--qa-fg",
    codeBackground: "--code-bg", codeForeground: "--code-fg",
    sidebar: "--sidebar", sidebarForeground: "--sidebar-fg", sidebarMutedForeground: "--sidebar-muted-fg",
    sidebarControlSurface: "--sidebar-control", sidebarRowHover: "--row-hover", sidebarRowActive: "--row-active",
    sidebarRowSelected: "--row-selected", sidebarBorder: "--sidebar-border", toolbarBorder: "--toolbar-border",
  };

  /**
   * Writes a palette into the CSS variables. Null: the stock palette in
   * styles.css. `fonts`: { sans, mono } font families, or empty for the stock ones.
   */
  function apply(pal, fonts) {
    const root = document.documentElement;
    if (!pal) {
      for (const cssVar of Object.values(VARS)) root.style.removeProperty(cssVar);
      root.style.removeProperty("--text-muted-overlay");
      delete root.dataset.theme;
      root.style.colorScheme = "";
    } else {
      const { appearance, colors } = pal;
      root.dataset.theme = appearance;
      root.style.colorScheme = appearance;
      for (const [role, cssVar] of Object.entries(VARS)) {
        const v = colors[role];
        if (typeof v === "string" && v.trim() && !/[;{}]/.test(v)) root.style.setProperty(cssVar, v.trim());
        else root.style.removeProperty(cssVar);
      }
      // Muted text solved against the overlay surface too, so dialogs, menus and
      // toasts keep the same contrast as the canvas.
      const overlay = parse(colors.surfaceOverlay);
      const text = parse(colors.text);
      if (overlay && text) root.style.setProperty("--text-muted-overlay", rgbStr(mutedText(overlay, text)));
      else root.style.removeProperty("--text-muted-overlay");
    }
    const safeFont = (f) => typeof f === "string" && f.trim() && !/[;{}<>]/.test(f);
    for (const [key, cssVar, stock] of [["sans", "--font-sans", "--font-sans-stock"], ["mono", "--font-mono", "--font-mono-stock"]]) {
      const f = fonts && fonts[key];
      if (safeFont(f)) root.style.setProperty(cssVar, `${f.trim()}, var(${stock})`);
      else root.style.removeProperty(cssVar);
    }
    return pal ? pal.appearance : "dark";
  }

  return { apply, resolve, palette, withContrast, vivid };
})();

// macOS: T3 Code shows the Apple system font there, so the sans stack puts it first (styles.css).
if (/Mac/i.test(navigator.platform || navigator.userAgent || "")) document.documentElement.dataset.os = "mac";
