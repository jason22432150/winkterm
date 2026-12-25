# WinkTerm standalone Windows pseudoconsole patch

Source: MIT-licensed portable-pty 0.9.0 from crates.io (crate archive SHA-256 b4a596a2b3d2752d94f51fac2d4a96737b8705dddd311a32b9af47211f08671e). Cargo.toml, upstream source and examples retained; LICENSE.md contains its original notice. Differences from the locked archive are limited to these two upstream source files:

- src/win/psuedocon.rs: create the backend's independent pseudoconsole in default VT mode (flags 0). Do not inherit a cursor from a nonexistent parent UI or request Win32-input mode for an xterm.js VT client. No keyboard input is synthesized.
- src/win/mod.rs: return the real Win32 termination result for both the child and its cloned killer; do not ignore an error or invert the BOOL result. Poll the native process signal (including final exit code 259), and propagate OS errors rather than treating them as a still-running child.

Microsoft documents the headless cursor-query and shutdown deadlock in [Creating a Pseudoconsole session](https://learn.microsoft.com/en-us/windows/console/creating-a-pseudoconsole-session#ending-the-pseudoconsole-session). [ClosePseudoConsole](https://learn.microsoft.com/en-us/windows/console/closepseudoconsole) requires output to stay drained on pre-24H2 systems. Unix transport is unchanged. Reassess both deltas before bumping the dependency.
