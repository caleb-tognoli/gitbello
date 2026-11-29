//! Whether the network connection is metered (a phone hotspot, a capped
//! plan): auto-fetch waits while it is (`auto_fetch_on_metered` overrides).
//!
//! Windows asks the Network List Manager for the connection's cost, Linux
//! asks NetworkManager over D-Bus (`busctl`), and anything else, or a failed
//! question, is [`Metered::Unknown`], which fetches as before.
//! `GITBELLO_METERED=yes|no` overrides the answer (manual and visual tests).

/// What the OS says of the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metered {
    Yes,
    No,
    Unknown,
}

impl Metered {
    pub fn is_metered(self) -> bool {
        self == Self::Yes
    }
}

/// Asks the OS; blocks for up to about two seconds, so call it on a worker.
pub fn connection() -> Metered {
    match std::env::var("GITBELLO_METERED").as_deref() {
        Ok("yes" | "1" | "true") => return Metered::Yes,
        Ok("no" | "0" | "false") => return Metered::No,
        _ => {}
    }
    imp::connection()
}

/// NetworkManager's `Metered` property as `busctl get-property` prints it
/// (`u 1`): NM_METERED_YES (1) and GUESS_YES (3, a phone's tethering, say)
/// are metered, NO (2) and GUESS_NO (4) are not, UNKNOWN (0) is unknown.
pub fn parse_busctl(output: &str) -> Metered {
    let mut words = output.split_whitespace();
    if words.next() != Some("u") {
        return Metered::Unknown;
    }
    match words.next().and_then(|n| n.parse::<u32>().ok()) {
        Some(1 | 3) => Metered::Yes,
        Some(2 | 4) => Metered::No,
        _ => Metered::Unknown,
    }
}

const NLM_CONNECTION_COST_UNRESTRICTED: u32 = 0x1;
const NLM_CONNECTION_COST_FIXED: u32 = 0x2;
const NLM_CONNECTION_COST_VARIABLE: u32 = 0x4;
const NLM_CONNECTION_COST_OVERDATALIMIT: u32 = 0x1_0000;
const NLM_CONNECTION_COST_ROAMING: u32 = 0x4_0000;

/// Windows' connection cost flags (`NLM_CONNECTION_COST`): a fixed or
/// variable plan (what "Metered connection" in Settings sets), roaming or
/// past the data limit is metered; unrestricted is not; none is unknown.
pub fn classify_cost(cost: u32) -> Metered {
    let metered = NLM_CONNECTION_COST_FIXED
        | NLM_CONNECTION_COST_VARIABLE
        | NLM_CONNECTION_COST_OVERDATALIMIT
        | NLM_CONNECTION_COST_ROAMING;
    if cost & metered != 0 {
        Metered::Yes
    } else if cost & NLM_CONNECTION_COST_UNRESTRICTED != 0 {
        Metered::No
    } else {
        Metered::Unknown
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use super::{classify_cost, Metered};
    use std::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // DCB00C01-570F-4A9B-8D69-199FDBA5723B
    const CLSID_NETWORK_LIST_MANAGER: Guid = Guid {
        data1: 0xDCB0_0C01,
        data2: 0x570F,
        data3: 0x4A9B,
        data4: [0x8D, 0x69, 0x19, 0x9F, 0xDB, 0xA5, 0x72, 0x3B],
    };
    // DCB00008-570F-4A9B-8D69-199FDBA5723B
    const IID_INETWORK_COST_MANAGER: Guid = Guid {
        data1: 0xDCB0_0008,
        data2: 0x570F,
        data3: 0x4A9B,
        data4: [0x8D, 0x69, 0x19, 0x9F, 0xDB, 0xA5, 0x72, 0x3B],
    };
    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_ALL: u32 = 0x17;
    const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;

    /// `INetworkCostManager`'s vtable: IUnknown's three methods, then
    /// GetCost, GetDataPlanStatus and SetDestinationAddresses.
    #[repr(C)]
    struct CostManagerVtbl {
        query_interface: usize,
        add_ref: usize,
        release: unsafe extern "system" fn(this: *mut c_void) -> u32,
        get_cost: unsafe extern "system" fn(
            this: *mut c_void,
            cost: *mut u32,
            dest: *const c_void,
        ) -> i32,
        get_data_plan_status: usize,
        set_destination_addresses: usize,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            clsid: *const Guid,
            outer: *mut c_void,
            context: u32,
            iid: *const Guid,
            out: *mut *mut c_void,
        ) -> i32;
    }

    /// Balances a successful CoInitializeEx on this thread.
    struct ComScope;

    impl Drop for ComScope {
        fn drop(&mut self) {
            // SAFETY: only built after CoInitializeEx succeeded here.
            unsafe { CoUninitialize() };
        }
    }

    pub fn connection() -> Metered {
        // SAFETY: plain values; S_OK and S_FALSE both need CoUninitialize,
        // RPC_E_CHANGED_MODE (an apartment already set up) does not, and
        // COM works in either.
        let hr = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED) };
        let _scope = if hr >= 0 {
            Some(ComScope)
        } else if hr == RPC_E_CHANGED_MODE {
            None
        } else {
            return Metered::Unknown;
        };
        let mut manager: *mut c_void = ptr::null_mut();
        // SAFETY: the GUIDs are valid for the call and `manager` receives an
        // interface pointer we release below.
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_NETWORK_LIST_MANAGER,
                ptr::null_mut(),
                CLSCTX_ALL,
                &IID_INETWORK_COST_MANAGER,
                &mut manager,
            )
        };
        if hr < 0 || manager.is_null() {
            return Metered::Unknown;
        }
        let mut cost: u32 = 0;
        // SAFETY: `manager` is a live INetworkCostManager, whose first
        // field is its vtable; a null destination asks for the machine's
        // connection cost. Released once.
        let hr = unsafe {
            let vtbl = &**(manager as *mut *const CostManagerVtbl);
            let hr = (vtbl.get_cost)(manager, &mut cost, ptr::null());
            (vtbl.release)(manager);
            hr
        };
        if hr < 0 {
            return Metered::Unknown;
        }
        classify_cost(cost)
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{parse_busctl, Metered};
    use std::process::{Command, Stdio};

    pub fn connection() -> Metered {
        let output = Command::new("busctl")
            .args([
                "--system",
                "--timeout=2",
                "get-property",
                "org.freedesktop.NetworkManager",
                "/org/freedesktop/NetworkManager",
                "org.freedesktop.NetworkManager",
                "Metered",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        match output {
            Ok(out) if out.status.success() => parse_busctl(&String::from_utf8_lossy(&out.stdout)),
            _ => Metered::Unknown,
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::Metered;

    pub fn connection() -> Metered {
        Metered::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busctl_values_map_to_metered() {
        assert_eq!(parse_busctl("u 1\n"), Metered::Yes);
        assert_eq!(parse_busctl("u 3\n"), Metered::Yes);
        assert_eq!(parse_busctl("u 2\n"), Metered::No);
        assert_eq!(parse_busctl("u 4"), Metered::No);
        assert_eq!(parse_busctl("u 0\n"), Metered::Unknown);
        assert_eq!(parse_busctl(""), Metered::Unknown);
        assert_eq!(parse_busctl("s \"yes\""), Metered::Unknown);
    }

    #[test]
    fn cost_flags_map_to_metered() {
        assert_eq!(classify_cost(0x1), Metered::No);
        assert_eq!(classify_cost(0x2), Metered::Yes);
        assert_eq!(classify_cost(0x4), Metered::Yes);
        assert_eq!(classify_cost(0x1 | 0x4_0000), Metered::Yes);
        assert_eq!(classify_cost(0x1 | 0x1_0000), Metered::Yes);
        // Congested or approaching the limit alone is not metered.
        assert_eq!(classify_cost(0x1 | 0x2_0000 | 0x8_0000), Metered::No);
        assert_eq!(classify_cost(0), Metered::Unknown);
    }

    /// The real question to the OS returns without panicking (its answer
    /// depends on the machine).
    #[test]
    fn asking_the_os_answers() {
        let _ = imp::connection();
    }
}
