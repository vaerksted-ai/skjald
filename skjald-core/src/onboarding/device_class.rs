//! Device classes A to E: what a phone or iPad can honestly be asked to do, from the memory it reports.
//!
//! The classes are the ones in the release review (`docs/release-review/02-local-processing.md`, section 3).
//! RAM is in MiB because devices report less than their marketed size (a "4 GB" iPhone reports about 3.7 GiB, a
//! "3 GB" one about 2.8 GiB). The boundaries are derived, not measured on a device; chip generation (the
//! review's tie-break) is not looked at here.
//!
//! | class | reported RAM | what it gets |
//! |---|---|---|
//! | A | 7 GiB and up | local, full |
//! | B | 5 to 7 GiB | local |
//! | C | 3.5 to 5 GiB | local, basic, honest limits |
//! | D | 2.5 to 3.5 GiB | too small to process meetings on the device: Cloud, with a small free allowance |
//! | E | under 2.5 GiB | the same, and not a device the app can promise anything on |
//!
//! Pure functions only; the app reaches them through `device_class_info` in `skjald-ffi`.

use super::builtin_ai::recommend_ios_summary_model;
use super::config::recommend_ios_transcript_engine;

/// Class C starts here (a "4 GB" device reports about 3.7 GiB). Below it a phone is class D or E.
pub const CLASS_C_MIN_MIB: u64 = 3584;
/// Class D starts here. Below it a device is class E.
pub const CLASS_D_MIN_MIB: u64 = 2560;
/// Class B starts here (a "6 GB" device reports about 5.6 GiB); the same line as the large speech model and the 2B Writer.
pub const CLASS_B_MIN_MIB: u64 = 5 * 1024;
/// Class A starts here (an "8 GB" device reports about 7.5 GiB); the same line as the 4B Writer.
pub const CLASS_A_MIN_MIB: u64 = 7 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceClass {
    A,
    B,
    C,
    D,
    E,
}

/// The class of a device that reports `ram_mib` MiB of memory.
pub fn device_class(ram_mib: u64) -> DeviceClass {
    if ram_mib >= CLASS_A_MIN_MIB {
        DeviceClass::A
    } else if ram_mib >= CLASS_B_MIN_MIB {
        DeviceClass::B
    } else if ram_mib >= CLASS_C_MIN_MIB {
        DeviceClass::C
    } else if ram_mib >= CLASS_D_MIN_MIB {
        DeviceClass::D
    } else {
        DeviceClass::E
    }
}

impl DeviceClass {
    /// "A" to "E".
    pub fn letter(self) -> &'static str {
        match self {
            DeviceClass::A => "A",
            DeviceClass::B => "B",
            DeviceClass::C => "C",
            DeviceClass::D => "D",
            DeviceClass::E => "E",
        }
    }

    /// Whether the device can be asked to transcribe live and write up on itself. D and E cannot: they record, and
    /// the work goes to Skjald Cloud (or waits).
    pub fn processes_on_device(self) -> bool {
        !matches!(self, DeviceClass::D | DeviceClass::E)
    }

    /// Whether Cloud is the better place for long meetings on this device (class C and below).
    pub fn cloud_recommended(self) -> bool {
        matches!(self, DeviceClass::C | DeviceClass::D | DeviceClass::E)
    }

    /// Whether the device is meant to get the small free Cloud allowance (founder decision: reported RAM under about
    /// 3.5 GiB). Only the client's view: the service decides what an account is granted (`TRIAL_WORDS`).
    pub fn free_cloud_allowance(self) -> bool {
        matches!(self, DeviceClass::D | DeviceClass::E)
    }

    /// The speech model onboarding downloads for this class (provider, model). D and E keep the small one for import
    /// and short notes; they are not asked to transcribe live.
    pub fn default_speech(self, ram_mib: u64) -> (&'static str, &'static str) {
        recommend_ios_transcript_engine(ram_mib)
    }

    /// The write-up model onboarding downloads for this class.
    pub fn default_summary(self, ram_mib: u64) -> &'static str {
        recommend_ios_summary_model(ram_mib)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // What real devices report: SE 2 / XR about 2.8 GiB, iPhone 13 about 3.7 GiB, 13 Pro about 5.6 GiB, 15 Pro about 7.5 GiB.
    #[test]
    fn real_devices_land_in_their_class() {
        assert_eq!(device_class(1800), DeviceClass::E); // "2 GB"
        assert_eq!(device_class(2900), DeviceClass::D); // "3 GB"
        assert_eq!(device_class(3800), DeviceClass::C); // "4 GB"
        assert_eq!(device_class(5700), DeviceClass::B); // "6 GB"
        assert_eq!(device_class(7700), DeviceClass::A); // "8 GB"
    }

    #[test]
    fn the_edges_belong_to_the_higher_class() {
        assert_eq!(device_class(CLASS_D_MIN_MIB - 1), DeviceClass::E);
        assert_eq!(device_class(CLASS_D_MIN_MIB), DeviceClass::D);
        assert_eq!(device_class(CLASS_C_MIN_MIB - 1), DeviceClass::D);
        assert_eq!(device_class(CLASS_C_MIN_MIB), DeviceClass::C);
        assert_eq!(device_class(CLASS_B_MIN_MIB - 1), DeviceClass::C);
        assert_eq!(device_class(CLASS_B_MIN_MIB), DeviceClass::B);
        assert_eq!(device_class(CLASS_A_MIN_MIB - 1), DeviceClass::B);
        assert_eq!(device_class(CLASS_A_MIN_MIB), DeviceClass::A);
        assert_eq!(device_class(0), DeviceClass::E);
    }

    #[test]
    fn only_d_and_e_get_the_free_allowance_and_do_not_process_on_the_device() {
        for (class, on_device, allowance, cloud) in [
            (DeviceClass::A, true, false, false),
            (DeviceClass::B, true, false, false),
            (DeviceClass::C, true, false, true),
            (DeviceClass::D, false, true, true),
            (DeviceClass::E, false, true, true),
        ] {
            assert_eq!(class.processes_on_device(), on_device, "{class:?}");
            assert_eq!(class.free_cloud_allowance(), allowance, "{class:?}");
            assert_eq!(class.cloud_recommended(), cloud, "{class:?}");
        }
    }

    #[test]
    fn the_class_defaults_are_the_existing_tiers() {
        for ram in [1800u64, 2900, 3800, 5700, 7700] {
            let class = device_class(ram);
            assert_eq!(class.default_speech(ram), recommend_ios_transcript_engine(ram));
            assert_eq!(class.default_summary(ram), recommend_ios_summary_model(ram));
        }
        assert_eq!(device_class(5700).default_summary(5700), "qwen3.5:2b");
        assert_eq!(device_class(2900).default_speech(2900), ("localWhisper", "small-q5_1"));
        // A model is never recommended below the floor it is offered at.
        for ram in [1800u64, 2900, 3800, 5700, 7700] {
            let class = device_class(ram);
            let min = super::super::builtin_ai::ios_min_ram_mib(class.default_summary(ram));
            assert!(min.map_or(true, |m| ram >= m), "{ram}");
        }
    }

    #[test]
    fn letters_are_a_to_e() {
        let letters: Vec<_> = [DeviceClass::A, DeviceClass::B, DeviceClass::C, DeviceClass::D, DeviceClass::E].iter().map(|c| c.letter()).collect();
        assert_eq!(letters, ["A", "B", "C", "D", "E"]);
    }
}
