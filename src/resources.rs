use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourceSettings {
    /// Rows per SQLite transaction, clamped to 1,000..=20,000.
    pub batch_rows: usize,
    /// Maximum number of parsed batches waiting for SQLite, clamped to 1..=4.
    pub queue_batches: usize,
    /// Target memory budget for parser batches and the bounded queue, in MiB.
    pub memory_limit_mib: usize,
    /// Minimum free space on the database volume, in MiB.
    pub disk_reserve_mib: u64,
    /// Cooperative parser CPU duty target, 25..=100 percent.
    pub cpu_percent: usize,
}

impl Default for ResourceSettings {
    fn default() -> Self {
        Self { batch_rows: 10_000, queue_batches: 2, memory_limit_mib: 64, disk_reserve_mib: 256, cpu_percent: 75 }
    }
}

impl ResourceSettings {
    pub fn clamp(&mut self) {
        self.batch_rows = self.batch_rows.clamp(1_000, 20_000);
        self.queue_batches = self.queue_batches.clamp(1, 4);
        self.memory_limit_mib = self.memory_limit_mib.clamp(32, 256);
        let estimated_rows = self.memory_limit_mib.saturating_mul(1024).saturating_mul(1024) / ((self.queue_batches + 1) * 512);
        self.batch_rows = self.batch_rows.min(estimated_rows.max(1_000));
        self.disk_reserve_mib = self.disk_reserve_mib.clamp(256, 8192);
        self.cpu_percent = self.cpu_percent.clamp(25, 100);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_limits_are_clamped_to_safe_bounds() {
        let mut settings=ResourceSettings {
            batch_rows:0,queue_batches:99,memory_limit_mib:1,disk_reserve_mib:1,cpu_percent:0
        };
        settings.clamp();
        assert_eq!(settings.batch_rows,1_000);
        assert_eq!(settings.queue_batches,4);
        assert_eq!(settings.memory_limit_mib,32);
        assert_eq!(settings.disk_reserve_mib,256);
        assert_eq!(settings.cpu_percent,25);
    }

    #[test]
    fn defaults_are_laptop_conservative() {
        let settings=ResourceSettings::default();
        assert_eq!(settings.batch_rows,10_000);
        assert_eq!(settings.queue_batches,2);
        assert_eq!(settings.memory_limit_mib,64);
        assert_eq!(settings.disk_reserve_mib,256);
        assert!(settings.cpu_percent<=75);
    }
}
