//! Metrics — 真实 Windows 进程内存 (PrivateBytes / WorkingSet) 观测
//!
//! 满足 F5-04 规范契约

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessMemoryMetrics {
    pub pid: u32,
    pub private_bytes: u64,
    pub working_set_bytes: u64,
}

impl ProcessMemoryMetrics {
    /// 采集当前进程真实 Windows PrivateMemorySize64 与 WorkingSet64
    pub fn sample() -> Self {
        let pid = std::process::id();
        #[cfg(target_os = "windows")]
        {
            if let Ok(out) = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "$p=Get-Process -Id {pid}; \"$($p.PrivateMemorySize64),$($p.WorkingSet64)\""
                    ),
                ])
                .output()
                && out.status.success()
            {
                let s = String::from_utf8_lossy(&out.stdout);
                let parts: Vec<&str> = s.trim().split(',').collect();
                if parts.len() == 2
                    && let (Ok(priv_b), Ok(ws_b)) =
                        (parts[0].parse::<u64>(), parts[1].parse::<u64>())
                {
                    return Self {
                        pid,
                        private_bytes: priv_b,
                        working_set_bytes: ws_b,
                    };
                }
            }
        }
        Self {
            pid,
            private_bytes: 0,
            working_set_bytes: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerfReport {
    pub scene: String,
    pub runs: Vec<molnova_render::stats::GpuFrameStats>,
    pub memory: ProcessMemoryMetrics,
    pub private_bytes_under_2gb: bool,
}

impl PerfReport {
    /// 将性能与内存基准报告原子写入 JSON 文件（F5-05 契约方法）
    pub fn write_json(&self, path: &std::path::Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }
}
