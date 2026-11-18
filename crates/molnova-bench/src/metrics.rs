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
