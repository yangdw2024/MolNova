//! MolNova Core — 核心数据结构与科学计算
//!
//! 提供 SOA 布局的原子/键/分子数据结构，以及测量、选择、空间索引等核心算法。

// #![warn(missing_docs)]  // TODO: 后续阶段启用

pub mod atom;
pub mod bond;
pub mod element;
pub mod error;
pub mod measurement;
pub mod molecule;
pub mod residue;
pub mod selection;
pub mod sha256;
pub mod spatial;
pub mod storage;
pub mod trajectory;
pub mod units;
pub mod volume;

pub use error::{CoreError, Result};
pub use selection::SelectionSet;
pub use volume::{MAX_SAFE_VOXEL_COUNT, VolumeGrid};
