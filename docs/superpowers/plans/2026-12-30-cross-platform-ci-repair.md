# Cross-platform CI repair

Base 38faa66, GitHub Actions #9: all UI steps and Docker passed; Windows six MCP regression failures, Linux one PTY parser failure. User authorized all seven fixes on UI branch only.

- [x] Process lifecycle: query Windows process state with native handles, target test-owned subprocess for exit, retain reconnect/cleanup tests.
- [x] OAuth/secret files: normalize relative paths to POSIX for assertions; do not replace Windows security assertions with skips. Restrict file ACL to current user and LocalSystem before writing secrets, preserve POSIX 0600, secure existing OAuth key without rotation. Verify encryption and atomic failure behavior.
- [x] PTY fixture: parse printed TERM even adjacent to shell prompt, not echoed command and not partial output.
- [x] Run new failing regression first, focused + full isolated tests; independent review.
- [ ] Push UI branch only and dispatch Windows/Linux/Docker CI. No live inference, merge or packaging.

Verification: 415 backend tests and 51 frontend tests passed on Mac isolated test home. Seven earlier failing CI cases remain in suite; added seven regression tests. Independent review confirmed pywin32 b312 APIs; rejected link/reparse paths, preserve existing key without rotation, fail before writing on ACL error. Native Windows DACL and Linux PTY behavior still require CI. Windows dependency pywin32 312 was already present in failed CI; now explicitly pinned.
