// Bundles the preview into dist/, which the macOS application copies into
// its resources and loads in its typeset pane.
import { build } from "esbuild";
import { copyFileSync, mkdirSync, rmSync } from "node:fs";

if (process.argv.includes("--test")) {
  rmSync("dist-test", { recursive: true, force: true });
  await build({
    entryPoints: ["src/render.test.ts"],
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
mkdirSync("dist", { recursive: true });
await build({
  entryPoints: { preview: "src/preview.ts" },
  bundle: true,
  format: "iife",
  outdir: "dist",
  target: ["safari17"],
  minify: true,
  loader: { ".woff2": "file", ".woff": "file", ".ttf": "file" },
  assetNames: "fonts/[name]",
  logLevel: "info",
});
copyFileSync("index.html", "dist/index.html");
