/**
 * Writes out/preview.html: the built panel in four states, without Steam, Decky or Nightjar.
 *
 *   npm run preview     then open out/preview.html in a browser
 *
 * `steam.js` stands in for Steam's components, roughly in their look, and for the backend's
 * answers. The panel's own code is dist/index.js as it ships.
 */

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const code = (path) => readFileSync(at(path), "utf8").replaceAll("</script", "<\\/script");
const script = (path) => `<script>${code(path)}</script>`;

mkdirSync(at("out"), { recursive: true });
writeFileSync(
  at("out/preview.html"),
  `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>Nightjar's Decky panel</title>
<style>${readFileSync(at("preview/steam.css"), "utf8")}</style>
<body>
${script("node_modules/react/umd/react.production.min.js")}
${script("node_modules/react-dom/umd/react-dom.production.min.js")}
${script("preview/steam.js")}
<script type="module">
${code("dist/index.js").replace(/export \{ (\S+) as default \};/, "showPlugin($1);")}
</script>
</body>
</html>
`,
);
console.log(at("out/preview.html"));
