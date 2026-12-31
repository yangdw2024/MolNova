//! Consolidated harness for `verify_p2_01` and `verify_p2_03` through `verify_p2_10`.
//! Reduces 9 standalone MSVC test binary links to 1 without deleting or modifying any assertions.

#[path = "verify_p2_01.rs"]
mod p2_01;
#[path = "verify_p2_03.rs"]
mod p2_03;
#[path = "verify_p2_04.rs"]
mod p2_04;
#[path = "verify_p2_05.rs"]
mod p2_05;
#[path = "verify_p2_06.rs"]
mod p2_06;
#[path = "verify_p2_07.rs"]
mod p2_07;
#[path = "verify_p2_08.rs"]
mod p2_08;
#[path = "verify_p2_09.rs"]
mod p2_09;
#[path = "verify_p2_10.rs"]
mod p2_10;
