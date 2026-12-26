// Palettes: every ground, text and button in one choice; none is the page's own neutral gray
// (style.css). A hue is laid thinly over the grays at nearly the same lightness, so what stands
// out stays the same, and every text reads on every ground (tests/colours.test.mjs). Green, orange
// and red keep their meaning: no palette changes --ok, --warn and --err.
const PALETTES = {
  ink: {
    night: { bg: "#000000", side: "#000000", sidefg: "#ffffff", panel: "#121212", panel2: "#1c1c1c", line: "#3a3a3a", fg: "#ffffff", muted: "#bdbdbd", faint: "#8f8f8f", field: "#0c0c0c", code: "#0a0a0a", userbg: "#212121", sel: "#1f1f1f", accent: "#ffffff", accentfg: "#000000", btn: "#ffffff", btn2: "#dedede", btnfg: "#000000", lit: "#ffffff" },
    day: { bg: "#ffffff", side: "#f2f2f2", sidefg: "#000000", panel: "#ffffff", panel2: "#efefef", line: "#cfcfcf", fg: "#000000", muted: "#454545", faint: "#6b6b6b", field: "#ffffff", code: "#f3f3f3", userbg: "#ececec", sel: "#e8e8e8", accent: "#000000", accentfg: "#ffffff", btn: "#000000", btn2: "#2e2e2e", btnfg: "#ffffff", lit: "#000000" },
  },
  pine: {
    night: { bg: "#161d19", side: "#0b120e", sidefg: "#e8efeb", panel: "#1f2622", panel2: "#272e2a", line: "#2d3430", fg: "#e8efeb", muted: "#9ea5a1", faint: "#7b827e", field: "#1b221e", code: "#101713", userbg: "#29302c", sel: "#262d29", accent: "#7bcba1", accentfg: "#08120c", btn: "#7bcba1", btn2: "#6bbb92", btnfg: "#08120c", lit: "#7bcba1" },
    day: { bg: "#ffffff", side: "#eaf0ed", sidefg: "#131916", panel: "#ffffff", panel2: "#ecf2ef", line: "#dee4e0", fg: "#131916", muted: "#585e5a", faint: "#787f7b", field: "#ffffff", code: "#f0f6f3", userbg: "#ecf2ef", sel: "#e8eeeb", accent: "#247852", accentfg: "#ffffff", btn: "#1f744f", btn2: "#056641", btnfg: "#ffffff", lit: "#42926b" },
  },
  plum: {
    night: { bg: "#1e191f", side: "#130e14", sidefg: "#f0ebf1", panel: "#272228", panel2: "#2f2a30", line: "#353036", fg: "#f0ebf1", muted: "#a6a1a7", faint: "#837e84", field: "#231e24", code: "#181319", userbg: "#312c32", sel: "#2e292f", accent: "#d7a0e3", accentfg: "#130d15", btn: "#d7a0e3", btn2: "#c691d3", btnfg: "#130d15", lit: "#d7a0e3" },
    day: { bg: "#ffffff", side: "#f1edf2", sidefg: "#19161a", panel: "#ffffff", panel2: "#f3eff4", line: "#e5e0e5", fg: "#19161a", muted: "#5f5a60", faint: "#807b81", field: "#ffffff", code: "#f7f3f8", userbg: "#f3eff4", sel: "#efebf0", accent: "#855290", accentfg: "#ffffff", btn: "#7e4d8a", btn2: "#703e7b", btnfg: "#ffffff", lit: "#9d6aa9" },
  },
  clay: {
    night: { bg: "#201917", side: "#150e0c", sidefg: "#f3ebe9", panel: "#292220", panel2: "#312a28", line: "#37302e", fg: "#f3ebe9", muted: "#a8a19f", faint: "#857e7c", field: "#251e1c", code: "#1a1311", userbg: "#332c2a", sel: "#302927", accent: "#e2a983", accentfg: "#170c09", btn: "#e2a983", btn2: "#d29a74", btnfg: "#170c09", lit: "#e2a983" },
    day: { bg: "#ffffff", side: "#f3edeb", sidefg: "#1b1614", panel: "#ffffff", panel2: "#f5efed", line: "#e7e1df", fg: "#1b1614", muted: "#615b59", faint: "#827b79", field: "#ffffff", code: "#f9f3f1", userbg: "#f5efed", sel: "#f1ebe9", accent: "#8e5b36", accentfg: "#ffffff", btn: "#885531", btn2: "#794722", btnfg: "#ffffff", lit: "#a8724d" },
  },
};
/** The chosen palette's values as it is now, by day or at night; null: the page's own. The starry look has its own sky and colours. */
function paletteNow() {
  const p = prefs.look !== "starry" && Object.hasOwn(PALETTES, prefs.palette || "") ? PALETTES[prefs.palette] : null;
  return p ? p[isDay() ? "day" : "night"] : null;
}
function applyPalette() {
  const r = document.documentElement.style, p = paletteNow();
  for (const k of Object.keys(PALETTES.ink.day)) if (p) r.setProperty("--" + k, p[k]); else r.removeProperty("--" + k);
}
/** The settings' row of palettes: each shows its own ground, page and button, as they are now.
    One comes whole; a colour of one's own is chosen over it afterwards. */
function palettePicker() {
  const row = el("div", "pals", ""), day = isDay();
  for (const k of ["", ...Object.keys(PALETTES)]) {
    const on = (prefs.palette || "") === k, b = el("button", "pal" + (on ? " cur" : ""), "<span class='pp'><i></i><i></i><i></i></span><b></b>");
    b.type = "button"; b.querySelector("b").textContent = t("pal." + (k || "neutral")); b.setAttribute("aria-pressed", String(on));
    const p = k ? PALETTES[k][day ? "day" : "night"] : day ? { side: "#ededed", bg: "#ffffff", btn: "#ffc46b" } : { side: "#101010", bg: "#1b1b1b", btn: "#ffc46b" };
    [...b.querySelectorAll("i")].forEach((x, i) => { x.style.background = [p.side, p.bg, p.btn][i]; });
    b.addEventListener("click", () => { prefs.palette = k; prefs.accent = ""; savePrefs(); applyAccent(); renderSettings(); });
    row.appendChild(b);
  }
  return row;
}
