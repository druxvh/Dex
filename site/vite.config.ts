import { resolve } from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

/** The landing page. It shows the notch with the same code as the app, from `ui/src`. */
export default defineConfig({
  root: import.meta.dirname,
  // Works at any address, such as a folder on GitHub Pages.
  base: "./",
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: { port: 1430, strictPort: true, fs: { allow: [resolve(import.meta.dirname, "..")] } },
  build: { outDir: resolve(import.meta.dirname, "dist"), emptyOutDir: true, target: "safari16" },
});
