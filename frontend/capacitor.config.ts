import type { CapacitorConfig } from "@capacitor/cli";

const config: CapacitorConfig = {
  appId: "com.winkterm.app",
  appName: "WinkTerm",
  // Next.js static export output (next build with output: 'export').
  webDir: "out",
  android: {
    // Packaged Android clients never transmit credentials over HTTP/WS.
    allowMixedContent: false,
  },
};

export default config;
