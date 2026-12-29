//! Windows runs programs without a window of their own on its slow, saving
//! cores. This one has none, but its text is what the player waits for.

use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
};

/// Asks for full speed. A Windows too old to know this has no saving cores.
pub fn full_speed() -> bool {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: the pointer and size are those of `state`, which outlives the call.
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        ) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::GetProcessInformation;

    #[test]
    fn windows_no_longer_chooses_the_speed() {
        let control = || {
            let mut state = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ..Default::default()
            };
            // SAFETY: as above, for writing.
            let read = unsafe {
                GetProcessInformation(
                    GetCurrentProcess(),
                    ProcessPowerThrottling,
                    (&raw mut state).cast(),
                    size_of_val(&state) as u32,
                )
            };
            assert_ne!(read, 0);
            (state.ControlMask, state.StateMask)
        };
        assert_eq!(control(), (0, 0));
        assert!(full_speed());
        assert_eq!(control(), (PROCESS_POWER_THROTTLING_EXECUTION_SPEED, 0));
    }
}
