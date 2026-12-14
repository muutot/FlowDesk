import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  test: {
    css: { include: [/\.css(?:\?|$)/] },
    exclude: ["**/node_modules/**", "**/dist/**", "**/build/**"],
  },
  server: {
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
    watch: {
      // Atomic-save temp dirs (".file.css.<pid>.<uuid>.tmpdir") appear next to
      // the source file; watching them races with the rename and kills the
      // dev server with EBUSY on Windows.
      ignored: [
        "**/target/**",
        "**/build/**",
        "**/src-tauri/**",
        "**/.git/**",
        "**/.*.tmpdir/**",
      ],
    },
  },
  build: {
    target: "es2022",
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (
            id.includes("node_modules") &&
            /[/\\](react|react-dom|scheduler)[/\\]/.test(id)
          )
            return "react-core";
          if (
            id.includes("node_modules") &&
            /[/\\](recharts|d3-[^/\\]+|@reduxjs|react-redux|immer|reselect)[/\\]/.test(
              id,
            )
          )
            return "charts";
        },
      },
    },
  },
});
