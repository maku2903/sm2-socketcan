//! Shared constants for the USB probe and the userspace transport.
/// USB vendor ID.
pub const VID: u16 = 0x20a2;
/// SM2 product ID.
pub const PID: u16 = 0x0001;
/// Vendor-specific USB interface.
pub const INTERFACE: u8 = 0;
/// Device-to-host endpoint.
pub const BULK_IN: u8 = 0x81;
/// Host-to-device endpoint.
pub const BULK_OUT: u8 = 0x02;

/// Bench-tested at 125, 250, 500 and 1000 kbit/s. Windows capture available at 500 kbit/s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Bitrate {
    /// 125 kbit/s.
    K125 = 125_000,
    /// 250 kbit/s.
    K250 = 250_000,
    /// 500 kbit/s.
    #[default]
    K500 = 500_000,
    /// 1 Mbit/s.
    M1 = 1_000_000,
}

impl core::str::FromStr for Bitrate {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "125000" => Ok(Self::K125),
            "250000" => Ok(Self::K250),
            "500000" => Ok(Self::K500),
            "1000000" => Ok(Self::M1),
            _ => Err("expected bitrate 125000, 250000, 500000 or 1000000"),
        }
    }
}

impl Bitrate {
    /// CAN1 profile. Offset 118 is relative to the payload.
    pub fn config(self) -> [u8; 284] {
        let mut cfg = [0; 284];
        cfg[114] = 1;
        cfg[116] = 1;
        cfg[118..122].copy_from_slice(&(self as u32).to_le_bytes());
        cfg[124] = 10;
        cfg[126] = 10;
        cfg
    }

    /// Zero mask and pattern.
    pub fn pass_all(self) -> [u8; 339] {
        self.pass_filter(false)
    }

    /// The filter compares the extended flag (mask offset 287, pattern 291).
    pub fn pass_filter(self, extended: bool) -> [u8; 339] {
        let mut cfg = [0; 339];
        cfg[..284].copy_from_slice(&self.config());
        cfg[122] = 1;
        cfg[287] = 0x80;
        if extended {
            cfg[291] = 0x80;
        }
        cfg
    }

    /// Append a second 55-byte PASS_FILTER.
    pub fn mixed_filter(self) -> [u8; 394] {
        let mut cfg = [0; 394];
        cfg[..339].copy_from_slice(&self.pass_filter(false));
        cfg[122] = 2;
        cfg[339..].copy_from_slice(&self.pass_filter(true)[284..]);
        cfg
    }
}

/// Mutually exclusive controller selectors for byte 117 of the CAN1 profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    /// Normal bus participation and automatic retransmission.
    #[default]
    Normal = 0,
    /// Receive without acknowledging frames.
    ListenOnly = 1,
    /// Controller loopback.
    Loopback = 2,
    /// Disable automatic retransmission.
    OneShot = 3,
}

impl Mode {
    /// Apply to every active profile, including both PASS_FILTER updates.
    pub fn apply<const N: usize>(self, mut profile: [u8; N]) -> [u8; N] {
        const {
            assert!(N >= 284);
        }
        profile[117] = self as u8;
        profile
    }
}

/// Build code from the active firmware parameter bank, not USB bcdDevice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Firmware(pub u32);

impl Firmware {
    /// Decode the 18-byte payload of command 0x83, excluding the USB header.
    pub fn from_info(data: &[u8]) -> Option<Self> {
        let data: &[u8; 18] = data.try_into().ok()?;
        Some(Self(u32::from_le_bytes([
            data[12], data[13], data[14], data[15],
        ])))
    }

    /// Image labels from the local collection. Matching IDs do not prove image identity.
    pub fn label(self) -> &'static str {
        match self.0 {
            0x0952 => "2.21.20",
            0x0971 => "2.21.21",
            0x0976 => "2.21.22",
            0x1060 => "2.21.31",
            0x1070 => "2.21.32",
            0x1096 => "2.21.35",
            _ => "unknown",
        }
    }

    /// Only this build has been verified with the current configuration and CAN codecs.
    pub fn supports_current_profile(self) -> bool {
        self.0 == 0x0976
    }
}

/// Logical USB slot and pin selection. Only CAN1 has physical bus coverage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Channel {
    /// OBD 6/14, USB slot 0.
    #[default]
    Can1,
    /// Experimental, OBD 3/11, USB slot 1.
    Can2,
    /// Experimental, OBD 12/13, USB slot 1.
    Can3,
}

impl Channel {
    /// Module option. Never allow two routes on the same controller.
    pub fn secondary(value: u32) -> Result<Option<Self>, &'static str> {
        match value {
            0 => Ok(None),
            2 => Ok(Some(Self::Can2)),
            3 => Ok(Some(Self::Can3)),
            _ => Err("expected 0, 2 or 3"),
        }
    }

    /// The low bit of command 0x1C selects the logical slot.
    pub fn slot(self) -> u8 {
        u8::from(self != Self::Can1)
    }

    /// Write only this channel, including its filters and queue reset.
    pub fn enable<E>(
        self,
        rate: Bitrate,
        mode: Mode,
        mut send: impl FnMut(u8, &[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut cfg = mode.apply(rate.mixed_filter());
        cfg[116] = match self {
            Self::Can1 => 1,
            Self::Can2 => 2,
            Self::Can3 => 6,
        };
        let start = 114 * self.slot() as usize;
        for n in 0..=2 {
            cfg[122] = n;
            send(0x50 + self.slot(), &cfg[start..284 + 55 * n as usize])?;
            if n == 0 {
                send(0x52, &[0x30 << (2 * self.slot())])?;
            }
        }
        Ok(())
    }

    /// Discard TX and disable only this slot.
    pub fn disable<E>(self, mut send: impl FnMut(u8, &[u8]) -> Result<(), E>) -> Result<(), E> {
        let result = send(0x52, &[0x10 << (2 * self.slot())]);
        let reset = match self {
            Self::Can1 => send(0x50, &[0; 284]),
            _ => send(0x51, &[0; 170]),
        };
        result.and(reset)
    }
}
