//! Consolidated harness for headless integration tests `verify_p0_04`, `verify_p0_05`, and `verify_p0_07`.
//! Reduces 3 standalone MSVC test binary links to 1 without deleting or modifying any assertions.

#[path = "verify_p0_04.rs"]
mod p0_04;
#[path = "verify_p0_05.rs"]
mod p0_05;
#[path = "verify_p0_07.rs"]
mod p0_07;
