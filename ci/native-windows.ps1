# Run ONLY on an isolated, disposable Windows AMD64 Cursor cloud worker
# with official MSVC, Python, Perl, Rust and Node already provisioned.
# Builds a native portable test ZIP; no install, remote push, login or signing.
param()
$ErrorActionPreference = 'Stop'
function Run([scriptblock] $Command) {
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "Native Windows command failed (exit $LASTEXITCODE)" }
}
function Require([bool] $Condition, [string] $Message) {
    if (-not $Condition) { throw $Message }
}
Require ($env:OS -eq 'Windows_NT' -and [Environment]::Is64BitOperatingSystem -and $env:PROCESSOR_ARCHITECTURE -eq 'AMD64') 'Native Windows AMD64 process required (not cross-compilation).'
$repo = (& git rev-parse --show-toplevel)
Require ($LASTEXITCODE -eq 0) 'Run inside the exact private source checkout.'
Set-Location $repo
$target = 'x86_64-pc-windows-msvc'
$hostLine = (& rustc -vV | Select-String '^host: ')
Require ($hostLine.Line -eq "host: $target") 'Native Rust MSVC x64 host required.'
Require ((& node --version) -match '^v24[.]') 'Node 24 required.'
Require ((& node -p 'process.arch') -eq 'x64') 'Native x64 Node required.'
Run { python -c 'import sys; assert sys.version_info >= (3,11)' }
Run { perl -v }
Require (-not (& git status --porcelain)) 'Use a clean disposable exact commit checkout.'
Require (-not (Get-ChildItem frontend -Force -Filter '.env*' | Where-Object { $_.Name -ne '.env.example' })) 'Do not build with private frontend env files.'
Require (-not (Test-Path 'ci-out/windows')) 'Use fresh generated output directories.'
# Tauri does not prune renamed Next.js chunks from an incremental target.
# Fail early rather than delete data or loosen the byte-for-byte checks.
foreach ($name in @('web','notices')) {
    Require (-not (Test-Path "desktop-rust/src-tauri/target/$target/release/$name")) 'Use a fresh disposable Tauri release resource tree; stale resources are not admissible.'
}
foreach ($name in @('TAURI_SIGNING_PRIVATE_KEY','TAURI_SIGNING_PRIVATE_KEY_PASSWORD','WINDOWS_CERTIFICATE','WINDOWS_CERTIFICATE_PASSWORD')) {
    Require (-not [Environment]::GetEnvironmentVariable($name)) 'Dedicated runner must have no release signing credentials.'
}
foreach ($name in @('CARGO_TARGET_DIR','NEXT_PUBLIC_API_URL','NEXT_PUBLIC_WS_URL','NEXT_PUBLIC_RUST_ANDROID','LIBSSH2_SYS_USE_PKG_CONFIG','OPENSSL_DIR','OPENSSL_LIB_DIR','OPENSSL_INCLUDE_DIR','OPENSSL_LIBS','OPENSSL_CONFIG_DIR','OPENSSL_NO_VENDOR','OPENSSL_STATIC')) {
    foreach ($var in @($name, "X86_64_PC_WINDOWS_MSVC_$name")) {
        # Empty is a valid environment value in newer PowerShell/.NET.
        # Delete the actual Env: item; never pass an empty Cargo target path.
        if (Test-Path "Env:$var") { Remove-Item -LiteralPath "Env:$var" }
        Require (-not (Test-Path "Env:$var")) "Could not unset $var"
    }
}
$env:OPENSSL_NO_VENDOR='0'
$env:X86_64_PC_WINDOWS_MSVC_OPENSSL_NO_VENDOR='0'
$env:OPENSSL_STATIC='1'
$env:X86_64_PC_WINDOWS_MSVC_OPENSSL_STATIC='1'
$env:LIBZ_SYS_STATIC='1'
$env:NEXT_TELEMETRY_DISABLED='1'
$env:NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH='1'
$env:NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC='1'
$env:CARGO_BUILD_JOBS='4'
$env:CARGO_PROFILE_DEV_DEBUG='0'
$env:CARGO_PROFILE_TEST_DEBUG='0'
$env:RUST_TEST_THREADS='4'
$out = Join-Path $repo 'ci-out/windows'
New-Item -ItemType Directory -Path $out | Out-Null
$pending = Join-Path $out 'pending'
New-Item -ItemType Directory -Path $pending | Out-Null
$tmp = Join-Path $out 'tmp'
New-Item -ItemType Directory -Path $tmp | Out-Null
$env:TEMP=$tmp
$env:TMP=$tmp

Run { rustc -V }
Run { cargo -V }
Run { node -v }
Run { node ci/check-lock-registry.mjs }
Run { node --test ci/check-lock-registry.test.mjs }
Run { python -B -m unittest discover -s desktop-rust/tests -p test_prepare.py -v }
Run { python -B ci/native-windows-package.test.py }
$opensslFeatures = (& cargo tree --locked --manifest-path backend-rust/Cargo.toml --target $target -e features -i openssl-sys)
Require ($LASTEXITCODE -eq 0 -and (($opensslFeatures -join ' ') -match 'openssl-sys feature "vendored"')) 'Cargo.lock-pinned vendored OpenSSL required.'
# Windows-only tests use a native fake CLI (never the actual user's Codex).
New-Item -ItemType Directory -Force -Path backend-rust/target | Out-Null
Run { rustc --edition=2021 backend-rust/tests/fixtures/codex_windows_fixture.rs -o backend-rust/target/codex-windows-fixture.exe }
Run { rustc --edition=2021 backend-rust/tests/fixtures/codex_account_fixture.rs -o backend-rust/target/codex-account-fixture.exe }
Run { cargo test --locked --all-targets --manifest-path backend-rust/Cargo.toml }
Run { cargo test --locked --manifest-path cli-rust/Cargo.toml }
Run { npm --prefix frontend ci --ignore-scripts --no-audit --no-fund }
$frontendTests = @(Get-ChildItem frontend/tests/*.test.mjs | ForEach-Object { $_.FullName })
Run { node --experimental-strip-types --test @frontendTests test/shared-pty-policy.test.mjs test/shared-chat-delivery.test.mjs }
Run { npm --prefix frontend run build }
Run { cargo build --locked --release --target $target --manifest-path backend-rust/Cargo.toml --bin winkterm-rust }
Run { python desktop-rust/prepare.py }

# tauri-build copies externalBin/resources to the native target output,
# exactly as in the Linux native gate. No mock desktop/web/sidecar is allowed.
Run { cargo build --locked --release --target $target --manifest-path desktop-rust/src-tauri/Cargo.toml --bin winkterm-desktop }
$native = Join-Path $repo "desktop-rust/src-tauri/target/$target/release"
$sidecar = Join-Path $repo "backend-rust/target/$target/release/winkterm-rust.exe"
$staged = Join-Path $repo 'desktop-rust/src-tauri'
# PowerShell 5 > redirects in UTF-16; write metadata with Python subprocess
# so inventory input is UTF-8 regardless of the shell version.
Run { python ci/cargo-metadata.py (Join-Path $pending 'desktop-cargo-metadata.json') 'desktop-rust/src-tauri/Cargo.toml' }
Run { python ci/cargo-metadata.py (Join-Path $pending 'backend-cargo-metadata.json') 'backend-rust/Cargo.toml' }
Run { python -B ci/native-windows-package.py $native $staged $sidecar $pending $repo }
$extracted = Join-Path $pending 'verified-extraction/winkterm-native-windows-x64-test'
$env:WINKTERM_REAL_SIDECAR = Join-Path $extracted 'winkterm-rust.exe'
$env:WINKTERM_REAL_WEB = Join-Path $extracted 'web'
try {
    Run { cargo test --locked --manifest-path desktop-rust/launcher-core/Cargo.toml -- --nocapture }
    Run { python backend-rust/tests/desktop_account_route_live.py $env:WINKTERM_REAL_SIDECAR (Join-Path $repo 'backend-rust/target/codex-account-fixture.exe') $env:WINKTERM_REAL_WEB }
} finally {
    Remove-Item Env:WINKTERM_REAL_SIDECAR -ErrorAction SilentlyContinue
    Remove-Item Env:WINKTERM_REAL_WEB -ErrorAction SilentlyContinue
}
# The OS entry point/WebView is part of acceptance, not just the sidecar.
& (Join-Path $repo 'ci/windows-desktop-smoke.ps1') -Bundle $extracted
# Only make the final output paths available after launcher acceptance succeeds.
Move-Item -LiteralPath (Join-Path $pending 'winkterm-native-windows-x64-test.zip') -Destination $out
Move-Item -LiteralPath (Join-Path $pending 'winkterm-native-windows-x64-test.zip.sha256') -Destination $out
Write-Host 'Native Windows x64 compile, archive/resource checks and packaged backend startup/auth/EOF and native window open/close completed. Unsigned portable test; no install, real login, inference or shared-terminal E2E claimed.'
