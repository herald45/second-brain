import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Dev: `sb serve` on 127.0.0.1:8787 answers /v1/ (same origin through the proxy).
export default defineConfig({
  plugins: [react()],
  server: { proxy: { "/v1": "http://127.0.0.1:8787" } },
  build: { outDir: "dist", sourcemap: false },
});
