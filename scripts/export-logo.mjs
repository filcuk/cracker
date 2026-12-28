// Exports the chosen logo ("B: Soft light" in logo-concepts.html) as plain SVGs:
//   assets/icon.svg        shaded, for the app/tray icons and README
//   assets/icon-small.svg  flat, for small UI sizes (widget header)
// Usage: node scripts/export-logo.mjs
import { readFileSync, writeFileSync } from "node:fs";

const dir = new URL("../assets/", import.meta.url);
const src = readFileSync(new URL("logo-concepts.html", dir), "utf8");
let js = src.slice(src.indexOf("<script>") + 8, src.lastIndexOf("</script>"));
// Keep the drawing code only; drop the page wiring at the end.
js = js.slice(0, js.indexOf("document.getElementById('theme')"));
const { softLight } = new Function(`${js}\nreturn { softLight };`)();

const wrap = (body) =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">${body.replace(/\s*\n\s*/g, " ")}</svg>\n`;
const opts = { id: "c", tile: false, ink: "currentColor" };
writeFileSync(new URL("icon.svg", dir), wrap(softLight.draw({ ...opts, mini: false, shade: true })));
writeFileSync(new URL("icon-small.svg", dir), wrap(softLight.draw({ ...opts, mini: true, shade: false })));
