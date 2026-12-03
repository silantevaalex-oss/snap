use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourceSettings {
    /// Rows per SQLite transaction, clamped to 1,000..=20,000.
    pub batch_rows: usize,
    /// Maximum number of parsed batches waiting for SQLite, clamped to 1..=4.
    pub queue_batches: usize,
    /// Minimum free space on the database volume, in MiB.
    pub disk_reserve_mib: u64,
    /// Cooperative parser CPU duty target, 25..=100 percent.
    pub cpu_percent: usize,
}

impl Default for ResourceSettings {
    fn default() -> Self {
        Self { batch_rows: 10_000, queue_batches: 2, disk_reserve_mib: 256, cpu_percent: 75 }
    }
}

impl ResourceSettings {
    pub fn clamp(&mut self) {
        self.batch_rows = self.batch_rows.clamp(1_000, 20_000);
        self.queue_batches = self.queue_batches.clamp(1, 4);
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
            batch_rows:0,queue_batches:99,disk_reserve_mib:1,cpu_percent:0
        };
        settings.clamp();
        assert_eq!(settings.batch_rows,1_000);
        assert_eq!(settings.queue_batches,4);
        assert_eq!(settings.disk_reserve_mib,256);
        assert_eq!(settings.cpu_percent,25);
    }

    #[test]
    fn defaults_are_laptop_conservative() {
        let settings=ResourceSettings::default();
        assert_eq!(settings.batch_rows,10_000);
        assert_eq!(settings.queue_batches,2);
        assert_eq!(settings.disk_reserve_mib,256);
        assert!(settings.cpu_percent<=75);
    }
}
