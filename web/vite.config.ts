import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

const server = process.env.ZENHA_SERVER ?? "http://127.0.0.1:8787";

export default defineConfig({
  plugins: [react()],
  build: { target: "es2023", assetsInlineLimit: 0 },
  worker: { format: "es" },
  server: {
    fs: { allow: [".", "../crates/zenha-core/third_party/dpdfnet"] },
    proxy: Object.fromEntries(
      ["/account", "/token", "/rooms", "/avatar", "/personal-hook"].map((path) => [path, server]),
    ),
  },
});
