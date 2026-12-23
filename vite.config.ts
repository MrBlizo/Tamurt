import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import { build } from "esbuild";
import { copyFileSync, mkdirSync, readFileSync, readdirSync } from "node:fs";
import { resolve } from "node:path";

/**
 * The file viewers (ui/src/viewer) run in a sealed frame that has no address of its own and may
 * not load anything, so each one is built into a single plain script that Tamurt hands to it.
 */
function viewers(): Plugin {
  const src = resolve(__dirname, "ui/src/viewer"), out = resolve(__dirname, "dist/viewer");
  return {
    name: "tamurt-viewers",
    async writeBundle() {
      mkdirSync(out, { recursive: true });
      await build({
        entryPoints: ["pdf", "word", "slides", "sheet", "simple"].map((n) => resolve(src, `${n}.ts`)),
        outdir: out, bundle: true, minify: true, format: "iife", target: "es2021", platform: "browser", legalComments: "none",
        define: { "process.env.NODE_ENV": '"production"', "import.meta.url": '"about:srcdoc"' },
        // PDF.js itself is bundled into its own viewer; PowerPoint files only use it for rare previews
        plugins: [{ name: "pdfjs", setup(b) { b.onResolve({ filter: /^pdfjs-dist/ }, (a) => (a.importer.includes("pptx-renderer") ? { path: a.path, external: true } : undefined)); } }],
        logOverride: { "empty-import-meta": "silent" },
      });
      copyFileSync(resolve(src, "frame.css"), resolve(out, "frame.css"));
      // what PDF.js reads only when a file needs it: decoders for scanned pages (JBIG2, fax, JPEG 2000),
      // character tables, and stand-ins for fonts that are not in the file
      const parts = resolve(out, "pdf");
      mkdirSync(parts, { recursive: true });
      for (const [dir, want] of [["wasm", /^(jbig2|openjpeg)\.wasm$/], ["cmaps", /\.bcmap$/], ["standard_fonts", /\.(pfb|ttf)$/]] as const) {
        const from = resolve(__dirname, "node_modules/pdfjs-dist", dir), files = readdirSync(from).filter((f) => want.test(f));
        if (!files.length) throw new Error(`pdfjs-dist/${dir} has none of the files the PDF viewer needs. Look at what this version of PDF.js brings.`);
        for (const f of files) copyFileSync(resolve(from, f), resolve(parts, f));
      }
      // a frame without an address can only start plain workers, not module ones
      await build({ entryPoints: [resolve(__dirname, "node_modules/pdfjs-dist/legacy/build/pdf.worker.min.mjs")], outfile: resolve(out, "pdf.worker.js"), bundle: true, minify: true, format: "iife", target: "es2021", define: { "import.meta.url": '"about:srcdoc"' }, legalComments: "none", logOverride: { "empty-import-meta": "silent" } });
      for (const n of ["pdf", "word", "slides", "sheet", "simple"]) if (/<\/script/i.test(readFileSync(resolve(out, `${n}.js`), "utf8"))) throw new Error(`dist/viewer/${n}.js contains "</script", which would end the frame's script early. Escape it in the source.`);
    },
  };
}

export default defineConfig({
  root: resolve(__dirname, "ui"),
  base: "./",
  plugins: [react(), viewers()],
  build: {
    outDir: resolve(__dirname, "dist"),
    emptyOutDir: true,
    target: "es2021",
    chunkSizeWarningLimit: 2000,
  },
});
