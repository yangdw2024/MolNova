//! MolNova 桌面应用入口
//!
//! P0-07: 最小 Windows 窗口
//! P0-08: 第一颗球体渲染

use anyhow::Result;
use tracing_subscriber::EnvFilter;

fn main() -> Result<()> {
    // 初始化日志
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    tracing::info!("MolNova v4.2 starting...");

    // 启动 GUI 应用
    molnova_app::run()?;

    Ok(())
}
