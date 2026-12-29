import { defineConfig, globalIgnores } from "eslint/config";
import nextVitals from "eslint-config-next/core-web-vitals";

export default defineConfig([
  ...nextVitals,
  // Keep newly introduced compiler-performance diagnostics visible during the
  // dependency-only migration. Existing correctness and security rules remain active.
  { rules: { "react-hooks/set-state-in-effect": "warn", "react-hooks/refs": "warn", "react-hooks/immutability": "warn" } },
  globalIgnores([".next/**", ".next-dev/**", "out/**", "next-env.d.ts"]),
]);
