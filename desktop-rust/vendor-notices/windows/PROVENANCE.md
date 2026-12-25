# Windows x64 private test: vendored native dependency notices

The original WinkTerm MITNC-1.0 license and prior MIT notice are separately
retained in the application. These are additional original notices copied
without alteration from checksum-pinned crates already in backend-rust/Cargo.lock:

- OpenSSL 3.6.3: openssl-src 300.6.1+3.6.3, SHA-256
  46eb8fb9fb3b61ce1c0f8a026c4c1a0714d3a9e138e7fbde78753ce2babc3846;
  embedded `openssl/LICENSE.txt`, [crate archive](https://static.crates.io/crates/openssl-src/openssl-src-300.6.1+3.6.3.crate).
- libssh2: libssh2-sys 0.3.4, SHA-256
  fce5a0b125f6aeac93b304b35f7f1e9f054aad29ddac57091928e41df3ccd233;
  embedded `libssh2/COPYING`, [crate archive](https://static.crates.io/crates/libssh2-sys/libssh2-sys-0.3.4.crate).
- zlib: libz-sys 1.1.33, SHA-256
  fee3f59f4321dab0c78d828942e7aa09d0bd8ad6e78a501977e6bf3d02938045;
  embedded `src/zlib/LICENSE`, [crate archive](https://static.crates.io/crates/libz-sys/libz-sys-1.1.33.crate).

These notices cover the three vendored native C libraries. They are not a
complete transitive license audit or authorization for public redistribution.
