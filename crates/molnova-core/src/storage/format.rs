//! Storage Format — `.mproj` 项目格式版本与校验契约
//!
//! 满足 F4-03 规范契约

/// 当前 `.mproj` 项目文件格式版本号
pub const MPROJ_FORMAT_VERSION: u32 = 1;

/// 支持读取的最低 `.mproj` 版本号
pub const MPROJ_MIN_SUPPORTED_VERSION: u32 = 1;
