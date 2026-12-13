pub fn pass_all_500k() -> [u8; 339] {
    crate::profile::Bitrate::K500.pass_all()
}

#[derive(Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    pub id: u32,
    pub extended: bool,
    pub remote: bool,
    pub dlc: u8,
    pub data: &'a [u8],
}

#[derive(Debug, PartialEq, Eq)]
pub enum RxError {
    Status,
    Length,
    Identifier,
    Dlc,
}

/// The adapter reads the TX ring twice, then tests mailbox 0.
/// The samples are not atomic and neither word is an ACK.
#[derive(Debug, PartialEq, Eq)]
pub struct QueueHint {
    /// Free slots in the software ring.
    pub available: u16,
    /// Ring occupancy plus one if the hardware mailbox is busy.
    pub pending: u16,
}

impl QueueHint {
    /// Conservative host limit based on observed queue depths. Poll without
    /// writing any new data when the estimated budget is exhausted.
    pub fn next_tx_limit(&self) -> usize {
        crate::MAX_TX
            .saturating_sub(self.pending as usize)
            .min(self.available as usize)
    }
}

pub fn poll(reply: &[u8]) -> Result<(QueueHint, impl Iterator<Item = Frame<'_>>), RxError> {
    let (&[a, b, c, d], records) = reply.split_first_chunk::<4>().ok_or(RxError::Length)?;
    let hint = QueueHint {
        available: u16::from_le_bytes([a, b]),
        pending: u16::from_le_bytes([c, d]),
    };
    const TX_CAPACITY: u16 = 640;
    if hint.available > TX_CAPACITY
        || hint.pending > TX_CAPACITY + 1
        || (hint.available == 0 && hint.pending == 0)
    {
        return Err(RxError::Status);
    }
    if !records.len().is_multiple_of(13) {
        return Err(RxError::Length);
    }
    for r in records.chunks_exact(13) {
        if r[4] > 8 {
            return Err(RxError::Dlc);
        }
        let raw = wire_id(r);
        let allowed = if raw & crate::EFF != 0 {
            0x9fff_ffff
        } else {
            0x7ff
        };
        if raw & !(allowed | crate::RTR) != 0 {
            return Err(RxError::Identifier);
        }
    }
    Ok((
        hint,
        records.chunks_exact(13).map(|r| {
            let raw = wire_id(r);
            let remote = raw & crate::RTR != 0;
            Frame {
                id: raw & !(crate::EFF | crate::RTR),
                extended: raw & crate::EFF != 0,
                remote,
                dlc: r[4],
                // SM2 may return stale mailbox bytes for RTR.
                data: if remote {
                    &[]
                } else {
                    &r[5..5 + r[4] as usize]
                },
            }
        }),
    ))
}

/// A poll can return multiple fixed-size CAN records following the status.
pub fn frames(reply: &[u8]) -> Result<impl Iterator<Item = Frame<'_>>, RxError> {
    Ok(poll(reply)?.1)
}

fn wire_id(r: &[u8]) -> u32 {
    u32::from_le_bytes([r[0], r[1], r[2], r[3]])
}
