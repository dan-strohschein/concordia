import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

import { withStaticLoading } from "./src/theme/staticLoading.ts";

export default defineConfig({
  // The first paint is the loading screen, before any script runs (ADR-0382).
  plugins: [react(), { name: "concordia-static-loading", transformIndexHtml: withStaticLoading }],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  test: { environment: "jsdom", include: ["tests/unit/**/*.test.ts?(x)"], globals: true },
});
