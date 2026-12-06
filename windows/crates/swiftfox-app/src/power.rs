use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE};
use windows::Win32::System::Memory::{
    CreateMemoryResourceNotification, LowMemoryResourceNotification,
    QueryMemoryResourceNotification,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

pub struct SleepMonitor(Option<HANDLE>);

impl SleepMonitor {
    pub fn new() -> Self {
        Self(unsafe { CreateMemoryResourceNotification(LowMemoryResourceNotification) }.ok())
    }

    pub fn policy(&self) -> SleepPolicy {
        let mut low_memory = BOOL::default();
        if let Some(handle) = self.0 {
            if unsafe { QueryMemoryResourceNotification(handle, &mut low_memory) }.is_ok()
                && low_memory.as_bool()
            {
                return SleepPolicy::LowMemory;
            }
        }
        let mut power = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.SystemStatusFlag == 1 {
            SleepPolicy::EnergySaver
        } else {
            SleepPolicy::Normal
        }
    }
}

impl Drop for SleepMonitor {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            let _ = unsafe { CloseHandle(handle) };
        }
    }
}

pub enum SleepPolicy {
    Normal,
    EnergySaver,
    LowMemory,
}

impl SleepPolicy {
    pub fn eligible(&self, index: usize, idle: Duration) -> bool {
        let (warm, seconds) = match self {
            Self::Normal => (1, 180),
            Self::EnergySaver => (1, 120),
            Self::LowMemory => (0, 15),
        };
        let limit = if index >= 8 { seconds.min(90) } else { seconds };
        index >= warm && idle >= Duration::from_secs(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_mac_background_tab_thresholds() {
        assert!(!SleepPolicy::Normal.eligible(0, Duration::from_secs(500)));
        assert!(!SleepPolicy::Normal.eligible(1, Duration::from_secs(179)));
        assert!(SleepPolicy::Normal.eligible(1, Duration::from_secs(180)));
        assert!(SleepPolicy::Normal.eligible(8, Duration::from_secs(90)));
        assert!(SleepPolicy::EnergySaver.eligible(1, Duration::from_secs(120)));
        assert!(SleepPolicy::LowMemory.eligible(0, Duration::from_secs(15)));
    }
}
