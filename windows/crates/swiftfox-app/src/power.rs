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
    pub fn may_unload(&self, idle: Duration) -> bool {
        let seconds = match self {
            Self::Normal => 300,
            Self::EnergySaver => 180,
            Self::LowMemory => 15,
        };
        idle >= Duration::from_secs(seconds)
    }

    pub fn eligible(&self, index: usize, idle: Duration) -> bool {
        let seconds = match self {
            Self::Normal => 180,
            Self::EnergySaver => 120,
            Self::LowMemory => 15,
        };
        let limit = if index >= 2 { seconds.min(60) } else { seconds };
        idle >= Duration::from_secs(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_mac_background_tab_thresholds() {
        assert!(SleepPolicy::Normal.eligible(0, Duration::from_secs(180)));
        assert!(!SleepPolicy::Normal.eligible(1, Duration::from_secs(179)));
        assert!(SleepPolicy::Normal.eligible(1, Duration::from_secs(180)));
        assert!(!SleepPolicy::Normal.eligible(2, Duration::from_secs(59)));
        assert!(SleepPolicy::Normal.eligible(2, Duration::from_secs(60)));
        assert!(SleepPolicy::EnergySaver.eligible(0, Duration::from_secs(120)));
        assert!(SleepPolicy::EnergySaver.eligible(2, Duration::from_secs(60)));
        assert!(SleepPolicy::LowMemory.eligible(0, Duration::from_secs(15)));
    }

    #[test]
    fn unloading_responds_to_energy_saver_and_memory_pressure() {
        for (policy, seconds) in [
            (SleepPolicy::Normal, 300),
            (SleepPolicy::EnergySaver, 180),
            (SleepPolicy::LowMemory, 15),
        ] {
            assert!(!policy.may_unload(Duration::from_secs(seconds - 1)));
            assert!(policy.may_unload(Duration::from_secs(seconds)));
        }
    }
}
