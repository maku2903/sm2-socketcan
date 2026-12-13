//! SM2 USB framing for classic CAN.
//! The first byte is the command on OUT and a status on observed IN responses.
use crate::profile;

#[derive(Debug, PartialEq, Eq)]
pub enum DecodeError {
    Incomplete,
    BadChecksum,
}

pub fn header(tag: u8, length: u16) -> [u8; 4] {
    let [lo, hi] = length.to_le_bytes();
    [
        tag,
        lo,
        hi,
        0x55u8.wrapping_add(tag).wrapping_add(lo).wrapping_add(hi),
    ]
}

#[derive(Debug, PartialEq, Eq)]
pub struct Packet<'a> {
    pub tag: u8,
    pub payload: &'a [u8],
}

/// Decode one packet and return any trailing bytes for the next call.
/// On Incomplete, retain the input and append the next USB transfer.
pub fn decode(bytes: &[u8]) -> Result<(Packet<'_>, &[u8]), DecodeError> {
    let (&[tag, lo, hi, sum], body) = bytes
        .split_first_chunk::<4>()
        .ok_or(DecodeError::Incomplete)?;
    let len = u16::from_le_bytes([lo, hi]);
    if header(tag, len)[3] != sum {
        return Err(DecodeError::BadChecksum);
    }
    let (payload, rest) = body
        .split_at_checked(len.into())
        .ok_or(DecodeError::Incomplete)?;
    Ok((Packet { tag, payload }, rest))
}

pub fn config_500k() -> [u8; 284] {
    profile::Bitrate::K500.config()
}

pub const EFF: u32 = 1 << 31;
pub const RTR: u32 = 1 << 30;

pub fn tx_standard<'a>(id: u16, data: &[u8], buf: &'a mut [u8; 16]) -> Option<&'a [u8]> {
    tx_data(id.into(), false, data, buf)
}

/// All data frames occupy 16 bytes, including padding after the DLC bytes.
pub fn tx_data<'a>(
    id: u32,
    extended: bool,
    data: &[u8],
    buf: &'a mut [u8; 16],
) -> Option<&'a [u8]> {
    let limit = if extended { 0x1fff_ffff } else { 0x7ff };
    if id > limit || data.len() > 8 {
        return None;
    }
    let wire = if extended { id | EFF } else { id };
    buf[..3].copy_from_slice(&[6, 0x3b, 1]);
    buf[3..7].copy_from_slice(&wire.to_le_bytes());
    buf[7] = data.len() as u8;
    buf[8..].fill(0);
    buf[8..8 + data.len()].copy_from_slice(data);
    Some(buf)
}

/// Command 0x1c: three control bytes, then 13 bytes per CAN record.
pub const MAX_TX: usize = 32;
const BATCH_SIZE: usize = 3 + MAX_TX * 13;

/// Drain only queued frames.
pub struct TxBatch {
    bytes: [u8; BATCH_SIZE],
    used: usize,
}
impl Default for TxBatch {
    fn default() -> Self {
        let mut bytes = [0; BATCH_SIZE];
        bytes[..3].copy_from_slice(&[4, 0x3b, 1]);
        Self { bytes, used: 3 }
    }
}
impl TxBatch {
    pub fn record_count(&self) -> usize {
        (self.used - 3) / 13
    }
    pub fn empty(&self) -> bool {
        self.used == 3
    }
    pub fn full(&self) -> bool {
        self.used == self.bytes.len()
    }
    pub fn push(&mut self, id: u32, extended: bool, data: &[u8]) -> Option<()> {
        if self.full() {
            return None;
        }
        let mut tmp = [0; 16];
        let msg = tx_data(id, extended, data, &mut tmp)?;
        self.bytes[0] = 6;
        self.bytes[self.used..self.used + 13].copy_from_slice(&msg[3..]);
        self.used += 13;
        Some(())
    }
    /// Remote request, with a requested length but no data bytes.
    pub fn push_remote(&mut self, id: u32, extended: bool, dlc: u8) -> Option<()> {
        if dlc > 8 {
            return None;
        }
        self.push(id, extended, &[])?;
        self.bytes[self.used - 10] |= (RTR >> 24) as u8;
        self.bytes[self.used - 9] = dlc;
        Some(())
    }
    /// Select the queue after filling the batch, preserving TX and wait bits.
    pub fn for_channel(&mut self, channel: crate::profile::Channel) -> &[u8] {
        self.bytes[0] = (self.bytes[0] & !1) | channel.slot();
        self.payload()
    }
    pub fn payload(&self) -> &[u8] {
        &self.bytes[..self.used]
    }
}
