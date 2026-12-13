// SPDX-License-Identifier: (GPL-2.0-only OR MIT)
//! One serialized request/reply stream per adapter, shared by both netdevs.
use crate::{
    ffi,
    profile::{Bitrate, Channel, Firmware, Mode},
    protocol,
};
use kernel::prelude::*;

pub(super) struct Transport {
    dev: *mut ffi::usb_device,
    pipe: u32,
    buffer: KVec<u8>,
    pub(super) awaiting_reply: bool,
    active: [Option<(Channel, Bitrate, Mode)>; 2],
    pub(super) paused: bool,
    pub(super) generation: usize,
    firmware: Firmware,
    desynced: bool,
}

// SAFETY: USB core keeps the parent alive until disconnect has joined both
// workers. Synchronous bulk operations can run on any thread under the mutex.
unsafe impl Send for Transport {}

impl Transport {
    pub(super) fn new(dev: *mut ffi::usb_device, number: u32) -> Self {
        Self {
            dev,
            pipe: (3 << 30) | (number << 8),
            buffer: KVec::new(),
            awaiting_reply: false,
            active: [None; 2],
            paused: false,
            generation: 0,
            firmware: Firmware(0),
            desynced: false,
        }
    }

    fn bulk(&mut self, tag: u8, endpoint: u8, size: usize) -> Result<usize> {
        let pipe = self.pipe | (u32::from(endpoint & 15) << 15) | u32::from(endpoint & 128);
        let mut actual = 0;
        // SAFETY: probe checked both endpoints. USB core retains the device
        // through disconnect. KVec is kmalloc-backed and the transfer is synchronous.
        let rc = unsafe {
            ffi::usb_bulk_msg(
                self.dev,
                pipe,
                self.buffer.as_mut_ptr().cast(),
                size as i32,
                &mut actual,
                500,
            )
        };
        if rc < 0
            && rc != ESHUTDOWN.to_errno()
            && rc != ENODEV.to_errno()
            && rc != ENOENT.to_errno()
        {
            pr_err!(
                "SM2 USB command {:#x} endpoint {:#x} errno {} actual {}/{}\n",
                tag,
                endpoint,
                rc,
                actual,
                size
            );
        }
        kernel::error::to_result(rc)?;
        Ok(actual as usize)
    }

    pub(super) fn command(&mut self, tag: u8, body: &[u8]) -> Result<&[u8]> {
        self.awaiting_reply = false;
        let n = 4 + body.len();
        if n > self.buffer.len() {
            return Err(EINVAL);
        }
        self.buffer[..4].copy_from_slice(&protocol::header(tag, body.len() as u16));
        self.buffer[4..n].copy_from_slice(body);
        // Replies contain no slot ID. Never let a peer consume a late reply.
        if self.desynced {
            return Err(EIO);
        }
        self.desynced = true;
        if self.bulk(tag, crate::profile::BULK_OUT, n)? != n {
            return Err(EREMOTEIO);
        }
        self.awaiting_reply = true;
        let count = self.bulk(tag, crate::profile::BULK_IN, self.buffer.len())?;
        let (p, tail) = protocol::decode(&self.buffer[..count]).map_err(|why| {
            pr_err!("SM2 command {:#x}: {:?}, {} bytes\n", tag, why, count);
            EBADMSG
        })?;
        self.desynced = !tail.is_empty();
        if p.tag != 0 || self.desynced {
            pr_err!(
                "SM2 command {:#x}: status {:#x}, {} extra bytes\n",
                tag,
                p.tag,
                tail.len()
            );
            return Err(EPROTO);
        }
        Ok(p.payload)
    }

    fn initialize(&mut self) -> Result {
        self.desynced = false;
        self.buffer.resize(4096, 0, GFP_KERNEL)?;
        let echo = [0, 2, 0xc1, 0x62];
        if self.command(0x86, &echo)? != echo {
            return Err(ENODEV);
        }
        let fw = Firmware::from_info(self.command(0x83, &[])?).ok_or(EPROTO)?;
        if !fw.supports_current_profile() {
            pr_err!("unsupported SM2 firmware {:#x} ({})\n", fw.0, fw.label());
            return Err(EOPNOTSUPP);
        }
        pr_info!("SM2 firmware {:#x} ({})\n", fw.0, fw.label());
        self.command(0x88, &[])?;
        self.command(0x50, &[0; 284])?;
        self.command(0x51, &[0; 170])?;
        self.firmware = fw;
        Ok(())
    }

    pub(super) fn start(
        &mut self,
        channel: Channel,
        rate: Bitrate,
        mode: Mode,
    ) -> Result<Firmware> {
        let slot = channel.slot() as usize;
        if self.paused || self.active[slot].is_some() {
            return Err(EBUSY);
        }
        if self.active == [None; 2] {
            self.initialize()?;
        }
        if let Err(e) = channel.enable(rate, mode, |tag, bytes| {
            self.command(tag, bytes).map(|_| ())
        }) {
            self.stop(channel);
            return Err(e);
        }
        self.active[slot] = Some((channel, rate, mode));
        Ok(self.firmware)
    }

    pub(super) fn stop(&mut self, channel: Channel) {
        self.active[channel.slot() as usize] = None;
        if !self.paused
            && !self.desynced
            && channel
                .disable(|tag, bytes| self.command(tag, bytes).map(|_| ()))
                .is_err()
        {
            pr_warn!("SM2 {:?} shutdown incomplete\n", channel);
        }
    }

    // Only resume a session after a fresh identity check. A reset loses
    // controller queues. Never copy old TX records back into the firmware.
    pub(super) fn resume(&mut self) -> Result {
        if self.active != [None; 2] {
            self.initialize()?;
            for (channel, rate, mode) in self.active.into_iter().flatten() {
                channel.enable(rate, mode, |tag, bytes| {
                    self.command(tag, bytes).map(|_| ())
                })?;
            }
        }
        self.generation = self.generation.wrapping_add(1);
        self.paused = false;
        Ok(())
    }

    // A delayed poll can precede the echo. Drain at most one such reply.
    // 0x62c1 is outside the valid pending range, so no valid queue hint
    // can be mistaken for this echo. Do not retry the original TX command.
    pub(super) fn resync(&mut self) -> Result {
        let result = self.check_echo();
        // Even a well-formed status error can be followed by our pending echo.
        self.desynced = result.is_err();
        result
    }

    fn check_echo(&mut self) -> Result {
        let echo = [0, 2, 0xc1, 0x62];
        self.desynced = false;
        let reply = self.command(0x86, &echo)?;
        if reply == echo {
            return Ok(());
        }
        let delayed = crate::rx::poll(reply).is_ok();
        self.desynced = true;
        if !delayed {
            return Err(EBADMSG);
        }
        let count = self.bulk(0x86, crate::profile::BULK_IN, self.buffer.len())?;
        let (p, tail) = protocol::decode(&self.buffer[..count]).map_err(|_| EBADMSG)?;
        if p.tag != 0 || !tail.is_empty() || p.payload != echo {
            return Err(EBADMSG);
        }
        self.desynced = false;
        Ok(())
    }
}
