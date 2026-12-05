import { fileURLToPath } from "node:url";
import path from "node:path";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

const root = path.dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { alias: { "@": path.resolve(root, "src") } },
  server: { port: 3101 },
  build: {
    // Privy + WalletConnect + viem are inherently large vendor chunks; the
    // SDK loads its modal chunks on demand. The limit documents that instead
    // of hiding an accidental regression behind a per-chunk split.
    chunkSizeWarningLimit: 2000,
    rollupOptions: {
      onwarn(warning, warn) {
        // Third-party packages (zod, ox, @privy-io) ship `/*#__PURE__*/`
        // comments Rollup cannot interpret. They are harmless and not ours.
        if (warning.code === "INVALID_ANNOTATION") return;
        warn(warning);
      },
      // No manualChunks: package-based groups form cycles (react <-> ui,
      // vendor <-> wallet) because Privy's SDK and React's ecosystem import
      // each other. Let Rollup keep its acyclic default split; the size limit
      // below covers the deliberately large vendor/app chunks.
    },
  },
});
