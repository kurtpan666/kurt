// Bundles the interface into dist/, which the server embeds.
import { build, context } from "esbuild";
import { cpSync, mkdirSync, rmSync, writeFileSync, readFileSync } from "node:fs";

const watch = process.argv.includes("--watch");
const test = process.argv.includes("--test");

if (test) {
  rmSync("dist-test", { recursive: true, force: true });
  await build({
    entryPoints: ["src/tex/render.test.ts"],
    bundle: true,
    platform: "node",
    format: "esm",
    outdir: "dist-test",
    outExtension: { ".js": ".mjs" },
    logLevel: "warning",
  });
  process.exit(0);
}

rmSync("dist", { recursive: true, force: true });
mkdirSync("dist/assets", { recursive: true });
// PDF.js runs its parser in a worker and needs its fonts and decoders.
mkdirSync("dist/pdfjs", { recursive: true });
cpSync("node_modules/pdfjs-dist/build/pdf.worker.min.mjs", "dist/pdfjs/pdf.worker.min.mjs");
for (const d of ["cmaps", "standard_fonts", "wasm", "iccs"]) {
  cpSync(`node_modules/pdfjs-dist/${d}`, `dist/pdfjs/${d}`, { recursive: true });
}
cpSync("img", "dist/img", { recursive: true });

const options = {
  entryPoints: { app: "src/main.ts" },
  bundle: true,
  format: "esm",
  splitting: true,
  outdir: "dist/assets",
  target: ["chrome120", "firefox120", "safari17"],
  minify: !watch,
  sourcemap: watch,
  loader: { ".woff2": "file", ".woff": "file", ".ttf": "file" },
  // The entry bundles carry a content hash too, so a browser never keeps an
  // old interface: the server caches hashed files forever and revalidates
  // index.html, which names the current ones.
  entryNames: watch ? "[name]" : "[name]-[hash]",
  assetNames: "[name]-[hash]",
  chunkNames: "[name]-[hash]",
  metafile: true,
  logLevel: "info",
};
if (watch) {
  writeFileSync("dist/index.html", readFileSync("index.html", "utf8"));
  const ctx = await context(options);
  await ctx.watch();
} else {
  const result = await build(options);
  const entry = (ext) =>
    Object.keys(result.metafile.outputs)
      .map((o) => o.replace(/^dist\//, "/"))
      .find((o) => o.startsWith("/assets/app-") && o.endsWith(ext));
  const js = entry(".js");
  const css = entry(".css");
  if (!js || !css) throw new Error("the entry bundles are missing from the build");
  writeFileSync("dist/index.html", readFileSync("index.html", "utf8").replace("/assets/app.js", js).replace("/assets/app.css", css));
}
