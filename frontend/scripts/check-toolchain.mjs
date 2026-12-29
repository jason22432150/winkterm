const [major, minor, patch] = process.versions.node.split(".").map(Number);
if (major !== 26 || minor < 15 || (minor === 15 && patch < 1)) {
  console.error("WinkTerm requires patched Node.js 26.15.1 or later in the 26.x LTS line. See .nvmrc.");
  process.exit(1);
}
