import { resolve } from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

const root = resolve(import.meta.dirname, "ui");

export default defineConfig({
  root,
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    outDir: resolve(import.meta.dirname, "dist"),
    emptyOutDir: true,
    target: "safari16",
    // Inlined fonts would need a looser content security policy.
    assetsInlineLimit: 0,
    rollupOptions: {
      input: ["overlay", "composer", "settings"].map((page) => resolve(root, `${page}.html`)),
    },
  },
  test: {
    environment: "jsdom",
    restoreMocks: true,
    dir: import.meta.dirname,
    include: ["{ui,site}/src/**/*.test.{ts,tsx}"],
  },
});
