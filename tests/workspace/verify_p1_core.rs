//! Consolidated harness for `verify_p1_01` through `verify_p1_13`.
//! Reduces 13 standalone MSVC test binary links to 1 without deleting or modifying any assertions.

#[path = "verify_p1_01.rs"]
mod p1_01;
#[path = "verify_p1_02.rs"]
mod p1_02;
#[path = "verify_p1_03.rs"]
mod p1_03;
#[path = "verify_p1_04.rs"]
mod p1_04;
#[path = "verify_p1_05.rs"]
mod p1_05;
#[path = "verify_p1_06.rs"]
mod p1_06;
#[path = "verify_p1_07.rs"]
mod p1_07;
#[path = "verify_p1_08.rs"]
mod p1_08;
#[path = "verify_p1_09.rs"]
mod p1_09;
#[path = "verify_p1_10.rs"]
mod p1_10;
#[path = "verify_p1_11.rs"]
mod p1_11;
#[path = "verify_p1_12.rs"]
mod p1_12;
#[path = "verify_p1_13.rs"]
mod p1_13;
