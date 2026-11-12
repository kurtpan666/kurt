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
writeFileSync("dist/index.html", readFileSync("index.html", "utf8"));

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
  assetNames: "[name]-[hash]",
  chunkNames: "[name]-[hash]",
  logLevel: "info",
};
if (watch) {
  const ctx = await context(options);
  await ctx.watch();
} else {
  await build(options);
}
