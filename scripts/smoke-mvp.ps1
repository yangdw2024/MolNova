# MolNova MVP Comprehensive Gate Runner (F4-05)
$ErrorActionPreference = "Stop"

cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --test verify_f4_05_mvp -- --nocapture
Write-Host "MVP GATE PASSED"
